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

use qs_units::{DBounds, DVec3};
use std::rc::Rc;

use qc_progs::{Definitions, Engine, Game, GameProfile, Progs, ReadOptions};
use qs_bsp::{Bsp, BspLoader};
use qs_map::{Brush, Item, MapFile, Surface, TexDef};
use qs_sim::{ClientId, LoadOptions, MaxPlayers, QcValue, UserCmd, World, WorldError};

use super::progs_with;
use crate::play_from_here::map;

/// One server frame at 72 frames a second, so the physics run every third (QW-5.2), as the
/// float `SV_Frame` takes (QW-5.1).
pub(super) const TIC: f64 = (1.0_f32 / 72.0) as f64;

/// The builtins the tests' QuakeC calls, and a `worldspawn` that precaches the player's model
/// the baselines need (QW-7.3) before `body`.
pub(super) fn source(worldspawn: &str, rest: &str) -> String {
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
pub(super) fn compiled(map: &[u8]) -> Vec<u8> {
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
        entity.items.push(Item::Brush(
            Brush::cuboid(
                DBounds::new(DVec3::from_array(min), DVec3::from_array(max)),
                &surface,
            )
            .unwrap(),
        ));
    }
    room_with(&pushers.to_bytes())
}

/// The game's files a QuakeWorld server reads as it starts: the two models `SV_CheckModel`
/// checks (QW-13.8), and nothing else.
pub(super) fn checked_models() -> qs_sim::ModelFiles {
    Rc::new(|name: &str| {
        ["progs/player.mdl", "progs/eyes.mdl"]
            .contains(&name)
            .then(|| name.as_bytes().to_vec())
    })
}

/// The options a QuakeWorld world loads with.
pub(super) fn options() -> LoadOptions {
    options_of(Game::QuakeWorld)
}

/// The options a world of `game` loads with, on the game's own engine.
fn options_of(game: Game) -> LoadOptions {
    LoadOptions {
        profile: GameProfile::own(game),
        ..LoadOptions::default()
    }
}

/// A QuakeWorld world of `progs` on `bsp`, loaded and settled.
pub(super) fn settled(progs: &Progs<'_>, bsp: &Bsp<'_>) -> World {
    settled_on(Engine::QuakeWorld, progs, bsp)
}

/// [`settled`] on `engine`.
pub(super) fn settled_on(engine: Engine, progs: &Progs<'_>, bsp: &Bsp<'_>) -> World {
    let options = LoadOptions {
        profile: GameProfile::new(Game::QuakeWorld, engine).unwrap(),
        ..LoadOptions::default()
    };
    let mut world = World::load(progs, "room", bsp, checked_models(), options).unwrap();
    world.settle(progs).unwrap();
    world
}

/// A QuakeWorld world of `progs` on `bsp` with two client slots, loaded and settled.
pub(super) fn two_players(progs: &Progs<'_>, bsp: &Bsp<'_>) -> World {
    let mut world = World::load(
        progs,
        "room",
        bsp,
        checked_models(),
        LoadOptions {
            maxplayers: MaxPlayers::new(2),
            ..options()
        },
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
pub(super) fn quake_world(source: &str) -> Vec<u8> {
    progs_with(Definitions::QuakeWorld, source)
}

pub(super) fn read(bytes: &[u8]) -> Progs<'_> {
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
// spec PRULE-1.5: QuakeWorld's runs an edict once for a value of its own clock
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
// spec PRULE-1.10: QuakeWorld's stops at a movetype it does not know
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
// spec PRULE-1.2: QuakeWorld's thinks again in the frame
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
// spec PRULE-1.3, PRULE-1.4: QuakeWorld's gravity has no scale, and what rises leaves the floor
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
    assert!(world.set_setting(&progs, "sv_gravity", 100.0).unwrap());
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
    assert!(world.set_setting(&progs, "sv_gravity", 2000.0).unwrap());
    frames(&mut world, &progs, 3);
    let s = entity(&global(&world, &progs, "s"));
    assert_eq!(float(&field(&world, &progs, s, "flags")), 512.0, "landed");
    let printed = world.take_console_output();
    assert_eq!(printed, [b"SV_StartSound: demon/dland2.wav not precacheed"]);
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
// spec PRULE-1.6: QuakeWorld's ltime waits for a push that was not blocked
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

// spec PHYS-3.7: a pusher with no brush model stays SOLID_NOT as it moves
#[test]
fn a_pusher_with_no_brush_model_stays_as_solid_as_it_was() {
    let bsp_bytes = compiled(&room_with_pushers());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let ball =
        "self.modelindex = 0; self.solid = 0; self.velocity = '0 0 48'; self.nextthink = 10;";
    let bytes = quake_world(&pusher_source("", ball));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    let lift = entity(&global(&world, &progs, "lift"));
    let before = vector(&field(&world, &progs, lift, "origin"));
    frames(&mut world, &progs, 3);
    assert_ne!(vector(&field(&world, &progs, lift, "origin")), before);
    assert_eq!(float(&field(&world, &progs, lift, "solid")), 0.0);
}

// spec QW-6.4: an entity standing on a pusher moves with it, by its origin
// spec PRULE-1.6: QuakeWorld's pusher adds to its rider's origin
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
// spec PRULE-1.7: QuakeWorld's pushes along a think's move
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
// spec PRULE-1.14: QuakeWorld's keeps a current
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
    for (definitions, contents) in [(Definitions::QuakeWorld, -9.0), (Definitions::Quake, -3.0)] {
        let bytes = progs_with(definitions, &text);
        let game = definitions.game();
        let progs = Progs::read_with(&bytes, ReadOptions::of(game)).unwrap();
        let mut world =
            World::load(&progs, "room", &bsp, checked_models(), options_of(game)).unwrap();
        world.settle(&progs).unwrap();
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
    let bytes = progs_with(Definitions::QuakeWorld, "");
    let progs = read(&bytes);
    let mut world = World::load(&progs, "room", &bsp, checked_models(), options()).unwrap();
    let Err(WorldError::Frame(error)) = world.settle(&progs) else {
        panic!("the baselines fail");
    };
    assert_eq!(
        error.message(),
        "SV_ModelIndex: model progs/player.mdl not precached"
    );
}

// spec QW-7.6: the server's settings are QuakeWorld's with its defaults, and Quake's own are not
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
    let send = |world: &mut World, text: &str| send(world, &progs, id, text);
    send(&mut world, "connect \"\\name\\player\"");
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
        checked_models(),
        LoadOptions {
            host: Some(first.host_state()),
            ..options()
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
    for text in ["connect \"\\name\\player\"", "spawn 1 0"] {
        send(&mut world, &progs, id, text);
    }
    assert_eq!(
        field(&world, &progs, 1, "netname"),
        QcValue::String(Vec::new())
    );
    send(&mut world, &progs, id, "spawn 2 0");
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

/// Frames enough for a command to reach the server and its reply to be acknowledged: the
/// client's first packet is dropped (QW-12.2) and `spawn`'s reply chokes the next packets for
/// a third of a second (QW-12.3).
const REPLY_FRAMES: usize = 60;

/// Client `id`'s command `text`, and the frames its reply takes.
fn send(world: &mut World, progs: &Progs<'_>, id: ClientId, text: &str) {
    world.client_command(id, text);
    frames(world, progs, REPLY_FRAMES);
}

/// Client `id` signed on with `userinfo` as the oracle's client does it: `connect` and `spawn`,
/// each given the frames of its reply, then the first `soundlist`, which starts its moves
/// (QW-11.1), and the next frame `begin`, up to the end of the frame that runs it; a client
/// refused gets the frames.
fn sign_on(world: &mut World, progs: &Progs<'_>, id: ClientId, userinfo: &str) {
    for text in [format!("connect \"{userinfo}\""), "spawn 1 0".to_owned()] {
        send(world, progs, id, &text);
    }
    world.client_command(id, "soundlist 1 0");
    world.frame(progs, TIC).unwrap();
    world.client_command(id, "begin 1");
    for _ in 0..REPLY_FRAMES {
        world.frame(progs, TIC).unwrap();
        if world.is_spawned(id) {
            return;
        }
    }
}

/// QuakeC for a walking player put at the room's start, `put` added to `PutClientInServer`,
/// counting its thinks, with `rest` after.
fn mover_source(worldspawn: &str, put: &str, rest: &str) -> String {
    source(
        worldspawn,
        &format!(
            ".float gravity, maxspeed;\n\
             float pre, post, lastft, touches;\n\
             entity toucher, blocker, pl;\n\
             void() info_player_start = {{}};\n\
             void() PutClientInServer = {{ self.solid = 3; self.movetype = 3; self.health = 100;\n\
             setsize(self, '-16 -16 -24', '16 16 32'); setorigin(self, '-200 0 24'); {put} }};\n\
             void() PlayerPreThink = {{ pre = pre + 1; lastft = frametime; }};\n\
             void() PlayerPostThink = {{ post = post + 1; }};\n\
             void() blocked_touch = {{ touches = touches + 1; toucher = other; }};\n\
             {rest}"
        ),
    )
}

/// A box in the player's way, 50 units ahead of its start, that counts its touches.
const BLOCKER: &str = "blocker = spawn(); blocker.solid = 2; blocker.touch = blocked_touch;\n\
                       setsize(blocker, '-8 -8 -8', '8 8 8'); setorigin(blocker, '-150 0 24');";

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

// spec QW-11.1: a spawned client's first two moves of the level are empty, each still run with
// the player's thinks around it
// spec QW-11.2: a command sets the view, the body's pitch a third of it, the buttons and the
// impulse, runs PlayerPreThink with the command's frametime, and moves the player
// spec QW-11.4: PlayerPostThink runs after each command
#[test]
fn a_client_moves_by_its_commands() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&mover_source("", "", ""));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    let id = ClientId::new(0).unwrap();
    sign_on(&mut world, &progs, id, "\\name\\player");
    assert_eq!(float(&global(&world, &progs, "pre")), 1.0);
    assert_eq!(float(&global(&world, &progs, "post")), 1.0);
    assert_eq!(float(&global(&world, &progs, "lastft")), 0.0);
    world.set_command(
        id,
        UserCmd {
            angles: [-30.0, 0.0, 0.0],
            forward: 200.0,
            buttons: 3,
            impulse: 5,
            ..UserCmd::default()
        },
    );
    frames(&mut world, &progs, 1);
    assert_eq!(float(&global(&world, &progs, "pre")), 2.0);
    assert_eq!(float(&global(&world, &progs, "lastft")), 0.013);
    let v_angle = vector(&field(&world, &progs, 1, "v_angle"));
    assert!((v_angle[0] + 30.0).abs() < 0.01, "{v_angle:?}");
    let angles = vector(&field(&world, &progs, 1, "angles"));
    assert!(close(angles[0], -v_angle[0] / 3.0), "{angles:?}");
    for (name, value) in [("button0", 1.0), ("button2", 1.0), ("impulse", 5.0)] {
        assert_eq!(float(&field(&world, &progs, 1, name)), value, "{name}");
    }
    frames(&mut world, &progs, 10);
    // forward, and off the ground: button 2 is the jump
    let origin = vector(&field(&world, &progs, 1, "origin"));
    assert!(
        origin[0] > -200.0 && origin[1] == 0.0 && origin[2] > 24.0,
        "{origin:?}"
    );
    // A frame of 0.1 seconds sends a command of 100 milliseconds, run as two of 50.
    world.frame(&progs, 0.1).unwrap();
    assert_eq!(float(&global(&world, &progs, "pre")), 14.0);
    assert_eq!(float(&global(&world, &progs, "post")), 13.0);
    assert_eq!(float(&global(&world, &progs, "lastft")), 0.05);
}

// spec QW-11.2: with fixangle set the body keeps its angles, while the move still takes the
// command's view
#[test]
fn fixangle_keeps_the_body() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    // The datagram clears fixangle once sent (QW-13.6), so StartFrame sets it again.
    let bytes = quake_world(&mover_source(
        "",
        "pl = self;",
        "void() StartFrame = { if (pl) pl.fixangle = 1; };",
    ));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    let id = ClientId::new(0).unwrap();
    sign_on(&mut world, &progs, id, "\\name\\player");
    world.set_command(
        id,
        UserCmd {
            angles: [-30.0, 45.0, 0.0],
            ..UserCmd::default()
        },
    );
    // Frames past sv_mintic, so StartFrame runs before each command (QW-5.2).
    for _ in 0..3 {
        world.frame(&progs, 0.05).unwrap();
    }
    let v_angle = vector(&field(&world, &progs, 1, "v_angle"));
    assert!(
        (v_angle[0] + 30.0).abs() < 0.01 && close(v_angle[1], 45.0),
        "{v_angle:?}"
    );
    assert_eq!(vector(&field(&world, &progs, 1, "angles")), [0.0; 3]);
}

// spec QW-11.2: a solid entity the player walks into stops it and runs its touch, once a
// command, with other the player
// spec QW-11.3: an entity the player owns is not a physent, so the player walks through it
#[test]
fn the_player_touches_what_stops_it_but_not_what_it_owns() {
    let walk = |engine: Engine, put: &str| {
        let bsp_bytes = compiled(&map());
        let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
        let bytes = quake_world(&mover_source(BLOCKER, put, ""));
        let progs = read(&bytes);
        let mut world = settled_on(engine, &progs, &bsp);
        let id = ClientId::new(0).unwrap();
        sign_on(&mut world, &progs, id, "\\name\\player");
        world.set_command(
            id,
            UserCmd {
                forward: 400.0,
                ..UserCmd::default()
            },
        );
        frames(&mut world, &progs, 60);
        (
            vector(&field(&world, &progs, 1, "origin"))[0],
            float(&global(&world, &progs, "touches")),
            float(&global(&world, &progs, "post")),
            global(&world, &progs, "toucher"),
        )
    };
    for engine in [Engine::QuakeWorld, Engine::Fteqw] {
        let (x, touches, posts, toucher) = walk(engine, "");
        assert!(x < -150.0 - 8.0 - 16.0 + 0.1, "{x}");
        assert!(touches >= 1.0 && touches < posts, "{touches} of {posts}");
        assert_eq!(entity(&toucher), 1);
        let (x, touches, _, _) = walk(engine, "blocker.owner = self;");
        assert!(x > -150.0, "{x}");
        assert_eq!(touches, 0.0);
    }
}

// spec QW-11.3: a solid BSP entity whose model index names no brush model is clipped as the
// box its physent last held, a point until a box entity has held it
#[test]
fn a_solid_bsp_entity_without_a_brush_is_the_last_box() {
    let walk = |worldspawn: &str, rest: &str| {
        let bsp_bytes = compiled(&map());
        let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
        let bytes = quake_world(&mover_source(&format!("{BLOCKER} {worldspawn}"), "", rest));
        let progs = read(&bytes);
        let mut world = settled(&progs, &bsp);
        let id = ClientId::new(0).unwrap();
        sign_on(&mut world, &progs, id, "\\name\\player");
        world.set_command(
            id,
            UserCmd {
                forward: 400.0,
                ..UserCmd::default()
            },
        );
        frames(&mut world, &progs, 60);
        vector(&field(&world, &progs, 1, "origin"))[0]
    };
    // A point at the blocker's origin stops the player's box 16 units short of it.
    let x = walk("blocker.solid = 4;", "");
    assert!(x > -150.0 - 16.0 - 0.1 && x < -150.0 - 16.0 + 0.1, "{x}");
    // Once the blocker has been a box, its physent keeps the box's bounds.
    let x = walk(
        "",
        "void() StartFrame = { if (post == 20) { blocker.solid = 4; \
         setorigin(blocker, blocker.origin); } };",
    );
    assert!(x < -150.0 - 8.0 - 16.0 + 0.1, "{x}");
}

// spec QW-11.4: a client's speed limit and gravity scale follow its edict's maxspeed and
// gravity from the frame after they are set
#[test]
fn the_move_limits_follow_the_edict() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let put = "self.maxspeed = 50; self.gravity = 0; setorigin(self, '-200 0 60');";
    let bytes = quake_world(&mover_source("", put, ""));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    let id = ClientId::new(0).unwrap();
    sign_on(&mut world, &progs, id, "\\name\\player");
    world.set_command(
        id,
        UserCmd {
            forward: 400.0,
            ..UserCmd::default()
        },
    );
    frames(&mut world, &progs, 20);
    let origin = vector(&field(&world, &progs, 1, "origin"));
    let velocity = vector(&field(&world, &progs, 1, "velocity"));
    assert_eq!(origin[2], 60.0);
    assert!(
        velocity[0] > 0.0 && velocity[0] <= 50.0 + 1e-3,
        "{velocity:?}"
    );
}

// spec QW-9.8: a spectator begins at the first info_player_start with its view 22 up, runs
// SpectatorConnect and, after each command, SpectatorThink, and no player thinks
// spec QW-9.5: a spectator key not 0 makes a spectator, its key replaced by *spectator 1
// spec QW-11.4: a spectator's command is followed by SpectatorThink
#[test]
fn a_spectator_begins_at_the_start() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let rest = "string(entity e, string k) infokey = #80;\n\
                float sconnects, sthinks, starred, keyed;\n\
                void() SpectatorConnect = { sconnects = sconnects + 1;\n\
                if (infokey(self, \"*spectator\") == \"1\") starred = 1;\n\
                if (infokey(self, \"spectator\") == \"\") keyed = 0; else keyed = 1; };\n\
                void() SpectatorThink = { sthinks = sthinks + 1; };";
    let bytes = quake_world(&mover_source("", "", rest));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    let id = ClientId::new(0).unwrap();
    sign_on(&mut world, &progs, id, "\\name\\spec\\spectator\\1");
    assert_eq!(
        vector(&field(&world, &progs, 1, "origin")),
        [-200.0, 0.0, 24.0]
    );
    assert_eq!(
        vector(&field(&world, &progs, 1, "view_ofs")),
        [0.0, 0.0, 22.0]
    );
    assert_eq!(float(&global(&world, &progs, "sconnects")), 1.0);
    assert_eq!(float(&global(&world, &progs, "starred")), 1.0);
    assert_eq!(float(&global(&world, &progs, "keyed")), 0.0);
    frames(&mut world, &progs, 3);
    assert_eq!(float(&global(&world, &progs, "sthinks")), 4.0);
    assert_eq!(float(&global(&world, &progs, "pre")), 0.0);
    assert_eq!(float(&global(&world, &progs, "post")), 0.0);
}

/// QuakeC that reads the first client's and the world's info strings each frame into `got`.
fn info_source(worldspawn: &str, look: &str) -> String {
    mover_source(
        worldspawn,
        "pl = self;",
        &format!(
            "string(entity e, string k) infokey = #80;\n\
             void(string n, string v) cvar_set = #72;\n\
             string got;\n\
             void() StartFrame = {{ {look} }};"
        ),
    )
}

/// `got` after `frames` more frames of a world of `source` whose first client signed on with
/// `userinfo` and then sent `commands`.
fn got(source: &str, userinfo: &str, commands: &[&str]) -> QcValue {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(source);
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    let id = ClientId::new(0).unwrap();
    sign_on(&mut world, &progs, id, userinfo);
    for text in commands {
        send(&mut world, &progs, id, text);
    }
    frames(&mut world, &progs, 2);
    global(&world, &progs, "got")
}

fn text(value: &QcValue) -> &[u8] {
    let QcValue::String(text) = value else {
        panic!("{value:?} is not a string");
    };
    text
}

// spec QW-9.4: the serverinfo holds the flagged settings, the version, the progs' checksum and
// the level's name
#[test]
fn the_serverinfo_holds_the_settings_and_the_level() {
    for (key, value) in [
        ("maxclients", &b"8"[..]),
        ("hostname", b"unnamed"),
        ("*version", b"2.40"),
        ("map", b"room"),
        ("needpass", b""),
    ] {
        let source = info_source("", &format!("got = infokey(world, \"{key}\");"));
        assert_eq!(text(&got(&source, "\\name\\player", &[])), value, "{key}");
    }
    let source = info_source("", "got = infokey(world, \"*progs\");");
    let progs = got(&source, "\\name\\player", &[]);
    assert!(
        !text(&progs).is_empty()
            && text(&progs)
                .iter()
                .all(|b| b.is_ascii_digit() || *b == b'-'),
        "{progs:?}"
    );
}

// spec QW-9.4: needpass is 1 for a players' password, 2 for a spectators', 3 for both, and none
// for "none"
// spec QW-9.5: a player without the password is refused, and one with it is let in with the
// key removed
#[test]
fn needpass_follows_the_passwords() {
    for (set, value) in [
        ("cvar_set(\"password\", \"pw\");", &b"1"[..]),
        ("cvar_set(\"spectator_password\", \"pw\");", b"2"),
        (
            "cvar_set(\"password\", \"pw\"); cvar_set(\"spectator_password\", \"s\");",
            b"3",
        ),
        ("cvar_set(\"password\", \"none\");", b""),
    ] {
        let source = info_source(set, "got = infokey(world, \"needpass\");");
        assert_eq!(
            text(&got(&source, "\\name\\player\\password\\pw", &[])),
            value,
            "{set}"
        );
    }
    let source = info_source(
        "cvar_set(\"password\", \"pw\");",
        "if (pl) got = infokey(pl, \"password\"); else got = \"refused\";",
    );
    assert_eq!(text(&got(&source, "\\name\\player", &[])), b"refused");
    assert_eq!(
        text(&got(&source, "\\name\\player\\password\\pw", &[])),
        b""
    );
}

// spec QW-9.5: the name is trimmed of spaces, unnamed for none or console; setinfo sets a key
// but a star key, and a change takes the name again
#[test]
fn the_userinfo_names_the_client() {
    let name = info_source("", "if (pl) got = pl.netname;");
    for (userinfo, value) in [
        ("\\name\\  bob \\rate\\25000", &b"bob"[..]),
        ("\\name\\console", b"unnamed"),
        ("\\team\\red", b"unnamed"),
    ] {
        assert_eq!(text(&got(&name, userinfo, &[])), value, "{userinfo}");
    }
    assert_eq!(
        text(&got(&name, "\\name\\bob", &["setinfo name carol"])),
        b"carol"
    );
    let team = info_source("", "if (pl) got = infokey(pl, \"team\");");
    assert_eq!(
        text(&got(&team, "\\name\\bob", &["setinfo team red"])),
        b"red"
    );
    let star = info_source("", "if (pl) got = infokey(pl, \"*x\");");
    assert_eq!(text(&got(&star, "\\name\\bob", &["setinfo *x 1"])), b"");
}

// spec QW-9.4: setting the level's name in the serverinfo looks the key up first, in the next
// of the info buffers, which a string QuakeC holds from it then reads
#[test]
fn the_map_set_takes_an_info_buffer() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let look = |extra: usize| {
        let rest = "string(entity e, string k) infokey = #80;\nstring got;";
        let worldspawn = format!(
            "got = infokey(world, \"hostname\"); {}",
            "infokey(world, \"hostname\"); ".repeat(extra)
        );
        let bytes = quake_world(&mover_source(&worldspawn, "", rest));
        let progs = read(&bytes);
        let world = settled(&progs, &bsp);
        text(&global(&world, &progs, "got")).to_vec()
    };
    // Three more lookups leave `got`'s buffer the next. The set's lookup of `map`, which the
    // serverinfo does not have yet, copies each value it passes there, the last `*progs`.
    let progs = look(3);
    assert!(
        !progs.is_empty() && progs.iter().all(u8::is_ascii_digit),
        "{progs:?}"
    );
    assert_eq!(look(2), b"unnamed");
}

// spec QW-9.5: a changed userinfo key goes to every client in the reliable datagram, which
// fails when a frame's changes fill it
#[test]
fn a_changed_key_fills_the_reliable_datagram() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&mover_source("", "", ""));
    let progs = read(&bytes);
    // Each change is 65 bytes: svc_setinfo, the slot, "a" and the value, each string ended;
    // 22 of them fit the 1450 bytes and the 23rd does not. A client's 71-byte commands fill
    // its own 1450-byte message first, so two clients share them, each a packet in one frame.
    let changes = |counts: [usize; 2]| {
        let mut world = two_players(&progs, &bsp);
        let ids = [ClientId::new(0).unwrap(), ClientId::new(1).unwrap()];
        for (id, name) in ids.into_iter().zip(["\\name\\bob", "\\name\\ann"]) {
            sign_on(&mut world, &progs, id, name);
        }
        frames(&mut world, &progs, REPLY_FRAMES);
        for (id, count) in ids.into_iter().zip(counts) {
            for n in 0..count {
                let value = if n % 2 == 0 { "x" } else { "y" }.repeat(60);
                world.client_command(id, format!("setinfo a {value}"));
            }
        }
        (0..REPLY_FRAMES).try_for_each(|_| world.frame(&progs, TIC))
    };
    changes([11, 11]).unwrap();
    let error = changes([12, 11]).unwrap_err();
    assert!(error.to_string().contains("allowoverflow"), "{error}");
}

// spec QW-9.5: a second spawned client with the same name is numbered
#[test]
fn a_duplicate_name_is_numbered() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&mover_source("", "", ""));
    let progs = read(&bytes);
    let mut world = two_players(&progs, &bsp);
    sign_on(&mut world, &progs, ClientId::new(0).unwrap(), "\\name\\bob");
    sign_on(&mut world, &progs, ClientId::new(1).unwrap(), "\\name\\BOB");
    assert_eq!(
        field(&world, &progs, 2, "netname"),
        QcValue::String(b"(1)BOB".to_vec())
    );
}

// spec QW-9.6: infokey reads a client's address, its ping, its userinfo, and "" for an edict
// that is not a client or the world
#[test]
fn infokey_reads_the_clients() {
    for (look, value) in [
        ("if (pl) got = infokey(pl, \"ip\");", &b"127.0.0.1"[..]),
        ("if (pl) got = infokey(pl, \"name\");", b"player"),
        ("if (pl) got = infokey(pl, \"nokey\");", b""),
        (
            "got = infokey(nextent(nextent(world)), \"ip\");",
            b"0.0.0.0",
        ),
        ("if (blocker) got = infokey(blocker, \"name\");", b""),
        ("got = infokey(world, \"nokey\");", b""),
    ] {
        let source = info_source(BLOCKER, look).replace(
            "string got;",
            "string got;\nentity(entity e) nextent = #47;",
        );
        assert_eq!(text(&got(&source, "\\name\\player", &[])), value, "{look}");
    }
    // The ping is the mean of the acknowledged frames' round trips (QW-12.7), each at least a
    // frame of 1/72 second, 13 milliseconds truncated.
    let source = info_source(BLOCKER, "if (pl) got = infokey(pl, \"ping\");");
    let ping: i32 = String::from_utf8(text(&got(&source, "\\name\\player", &[])).to_vec())
        .unwrap()
        .parse()
        .unwrap();
    assert!((13..9999).contains(&ping), "{ping}");
}

// spec QW-9.7: a client dropped by stuffcmd's "disconnect" runs ClientDisconnect with self its
// edict and loses its frags and userinfo
// spec QW-3.9: stuffcmd's "disconnect" drops the client as the frame's messages are sent
#[test]
fn a_dropped_client_disconnects() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let rest = "string(entity e, string k) infokey = #80;\n\
                void(entity e, string s) stuffcmd = #21;\n\
                entity left;\n\
                float disconnects;\n\
                string got;\n\
                void() ClientDisconnect = { disconnects = disconnects + 1; left = self; };\n\
                void() StartFrame = { if (pl) got = infokey(pl, \"name\");\n\
                if (pl.impulse == 9) { pl.impulse = 0; pl.frags = 5; stuffcmd(pl, \"disconnect\\n\"); } };";
    let bytes = quake_world(&mover_source("", "pl = self;", rest));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    let id = ClientId::new(0).unwrap();
    sign_on(&mut world, &progs, id, "\\name\\player");
    frames(&mut world, &progs, 3);
    assert_eq!(text(&global(&world, &progs, "got")), b"player");
    world.set_command(
        id,
        UserCmd {
            impulse: 9,
            ..UserCmd::default()
        },
    );
    frames(&mut world, &progs, 10);
    assert_eq!(float(&global(&world, &progs, "disconnects")), 1.0);
    assert_eq!(entity(&global(&world, &progs, "left")), 1);
    assert_eq!(float(&field(&world, &progs, 1, "frags")), 0.0);
    assert_eq!(text(&global(&world, &progs, "got")), b"");
    assert!(!world.is_spawned(id));
}

// spec QW-3.9: a slot marked to drop while no client uses it loses the mark when a client
// connects to it
#[test]
fn a_new_client_does_not_keep_an_old_drop() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let rest = "void(entity e, string s) stuffcmd = #21;\n\
                entity(entity e) nextent = #47;";
    let bytes = quake_world(&mover_source(
        "stuffcmd(nextent(world), \"disconnect\\n\");",
        "",
        rest,
    ));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    frames(&mut world, &progs, 2);
    let id = ClientId::new(0).unwrap();
    sign_on(&mut world, &progs, id, "\\name\\player");
    frames(&mut world, &progs, 2);
    assert!(world.is_spawned(id));
}

// spec QW-3.9: aim returns v_forward for a client whose userinfo asks for no aim, and else
// turns toward a target in reach
#[test]
fn noaim_keeps_the_aim_forward() {
    let target = "local entity t; t = spawn(); t.solid = 2; t.takedamage = 2;\n\
                  setsize(t, '-16 -16 -16', '16 16 16'); setorigin(t, '-100 30 60');\n\
                  cvar_set(\"sv_aim\", \"0.5\");";
    let rest = "vector(entity e, float s) aim = #44;\n\
                void(vector v) makevectors = #1;\n\
                void(string n, string v) cvar_set = #72;\n\
                vector aimed;\n\
                void() PlayerPostThink = { makevectors(self.v_angle); aimed = aim(self, 1000); };";
    let aimed = |userinfo: &str| {
        let bsp_bytes = compiled(&map());
        let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
        let bytes = quake_world(
            &mover_source(target, "", rest)
                .replace("void() PlayerPostThink = { post = post + 1; };\n", ""),
        );
        let progs = read(&bytes);
        let mut world = settled(&progs, &bsp);
        sign_on(&mut world, &progs, ClientId::new(0).unwrap(), userinfo);
        vector(&global(&world, &progs, "aimed"))
    };
    assert_eq!(aimed("\\name\\player\\noaim\\1"), [1.0, 0.0, 0.0]);
    let turned = aimed("\\name\\player");
    assert!(turned[2] > 0.0, "{turned:?}");
}

// spec QW-3.10: after each spawn function, and before each baseline, the signon moves to a new
// buffer once 938 bytes are in it, and the eighth fails
#[test]
fn the_signon_has_eight_buffers() {
    let load = |blobs: usize, small: bool| {
        let mut entities = "{\n\"classname\" \"blob\"\n}\n".repeat(blobs);
        if small {
            entities.push_str("{\n\"classname\" \"small\"\n}\n");
        }
        let bsp_bytes = compiled(&room_with(entities.as_bytes()));
        let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
        let rest = format!(
            "void(float to, string s) WriteString = #58;\n\
             void() blob = {{ WriteString(3, \"{}\"); }};\n\
             void() small = {{ WriteString(3, \"{}\"); }};",
            "x".repeat(937),
            "x".repeat(929)
        );
        let bytes = quake_world(&source("", &rest));
        let progs = read(&bytes);
        World::load(&progs, "room", &bsp, checked_models(), options())
            .and_then(|mut world| world.settle(&progs))
    };
    load(6, false).unwrap();
    // QW-3.10: 930 bytes stay after the last spawn function; the world's baseline of 16 bytes
    // then passes 938, and the first client slot's needs the eighth buffer.
    load(5, true).unwrap();
    for (blobs, small) in [(7, false), (6, true)] {
        let Err(error) = load(blobs, small) else {
            panic!("{blobs} full buffers and {small} move past the last");
        };
        assert!(
            error
                .to_string()
                .contains("sv.num_signon_buffers == MAX_SIGNON_BUFFERS-1"),
            "{error}"
        );
    }
}
