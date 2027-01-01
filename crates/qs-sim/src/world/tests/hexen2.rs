// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's server frame (H2-12) and its world's errors (H2-11), run on Hexen II's progs.

#![expect(
    clippy::float_cmp_const,
    reason = "test code: the flags are compared exactly"
)]

use qc_edict::system::SystemDefs;
use qc_progs::{Game, GameProfile, Progs, ReadOptions};
use qc_vm::ErrorKind;
use qs_bsp::BspFormat;
use qs_units::Vec3;

use super::{
    P, PLAYER_SIZE, Running, bsp_file, compile_hexen2, entity, ledge, ledge_over, plane, pool,
    run_on, running_from,
};
use crate::LoadOptions;
use crate::collision::test_entity_position;
use crate::fixtures::{MapSpec, node};
use crate::physics::rules::PhysicsRules;
use crate::physics::{BLOCKED_FLOOR, BLOCKED_WALL};
use crate::scenario::{NoDriver, Scenario};
use crate::world::WorldError;

/// The builtins these tests call, at Hexen II's numbers (`pr_cmds.c`, `pr_builtins`).
pub(crate) const H2_BUILTINS: &str = "\
void(entity e, vector o) setorigin = #2;
void(entity e, string m) setmodel = #3;
void(entity e, vector min, vector max) setsize = #4;
entity() spawn = #14;
void(vector v1, vector v2, float nomonsters, entity forent) traceline = #16;
string(string s) precache_model = #20;
void() droptofloor = #34;
";

/// `FL_ONGROUND`.
const ON_GROUND: f32 = 512.0;

/// The first map entity's edict: after the world, the client's slot and the 30 temporary
/// edicts (H2-2.1).
pub(crate) const FIRST: usize = 32;

/// [`ledge`] read as a Hexen II map.
pub(crate) fn hexen2_ledge() -> MapSpec {
    MapSpec {
        format: BspFormat::Hexen2,
        ..ledge()
    }
}

/// Hexen II's progs of `source` on `spec`, with `entities` and the model files `files`.
fn hexen2_on(
    spec: &MapSpec,
    source: &str,
    entities: &str,
    files: Vec<(String, Vec<u8>)>,
) -> Running {
    hexen2_with(spec, source, entities, files, LoadOptions::default())
}

/// [`hexen2_on`] with the host's load options.
pub(crate) fn hexen2_with(
    spec: &MapSpec,
    source: &str,
    entities: &str,
    files: Vec<(String, Vec<u8>)>,
    options: LoadOptions,
) -> Running {
    let progs = compile_hexen2(&format!("{H2_BUILTINS}{source}"));
    running_from(spec, progs, entities, files, options)
}

/// Hexen II's progs of `source` on the ledge.
pub(crate) fn hexen2_run(source: &str, entities: &str) -> Running {
    hexen2_on(&hexen2_ledge(), source, entities, Vec::new())
}

// spec H2-12.1: Hexen II steps a MOVETYPE_PUSHPULL entity, tosses MOVETYPE_BOUNCEMISSILE and
// MOVETYPE_SWIM, and stops at MOVETYPE_FOLLOW as at any bad movetype; Quake stops at all four
// spec H2-12.7: a bouncing missile feels no gravity, leaves a floor at twice its speed into
// it and does not land; a swimmer feels no gravity
// spec PRULE-1.10: Hexen II's moves three movetypes that stop Quake's
#[test]
fn hexen2_movetypes() {
    let source = format!(
        "void() pushable = {{ self.movetype = 13; self.solid = 3; {PLAYER_SIZE} \
         setorigin(self, self.origin); }};\n\
         void() ball = {{ self.movetype = 11; self.solid = 2; {PLAYER_SIZE} \
         self.velocity = '0 0 -400'; setorigin(self, self.origin); }};\n\
         void() fish = {{ self.movetype = 14; self.solid = 2; self.velocity = '10 0 0'; }};\n"
    );
    let entities = [
        entity("pushable", "50 0 100", ""),
        entity("ball", "-50 0 40", ""),
        entity("fish", "-500 0 100", ""),
    ]
    .concat();
    let mut run = hexen2_run(&source, &entities);
    run.frames(1, 0.1).unwrap();
    let w = &run.world;
    assert_eq!(w.vector(FIRST + 1, "velocity"), [0.0, 0.0, 400.0]);
    assert_eq!(w.float(FIRST + 1, "flags"), 0.0);
    // Out of water, a swimmer's move ends where it started (H2-11.6).
    assert_eq!(w.vector(FIRST + 2, "velocity"), [10.0, 0.0, 0.0]);
    assert_eq!(w.vector(FIRST + 2, "origin"), [-500.0, 0.0, 100.0]);
    run.frames(10, 0.1).unwrap();
    assert_eq!(run.world.float(FIRST, "flags"), ON_GROUND);
    assert!((run.world.vector(FIRST, "origin")[2] - 24.031_25).abs() < 1e-3);
    for movetype in ["11", "12", "13", "14"] {
        let keys = format!("\"movetype\" \"{movetype}\"\n");
        let odd = entity("odd", "0 0 0", &keys);
        let error = if movetype == "12" {
            hexen2_run("void() odd = { };\n", &odd)
                .frames(1, 0.1)
                .unwrap_err()
        } else {
            run_on(&ledge(), "void() odd = { };\n", &odd)
                .frames(1, 0.1)
                .unwrap_err()
        };
        let message = format!("SV_Physics: bad movetype {movetype}");
        assert!(error.to_string().contains(&message), "{error}");
    }
}

// spec H2-12.4: a bouncer that is in something solid stays where it is, and no other does
#[test]
fn a_bouncer_in_the_floor_stays() {
    for (movetype, height, moved) in [("10", 20.0, 0.0), ("10", 60.0, 12.0), ("11", 20.0, 20.0)] {
        let source = format!(
            "void() ball = {{ self.movetype = {movetype}; self.solid = 2; {PLAYER_SIZE} \
             self.velocity = '0 0 200'; setorigin(self, self.origin); }};\n"
        );
        let mut run = hexen2_run(&source, &entity("ball", &format!("0 0 {height}"), ""));
        run.frames(1, 0.1).unwrap();
        let found = run.world.vector(FIRST, "origin")[2] - height;
        assert!((found - moved).abs() < 0.01, "{movetype} {height}: {found}");
    }
}

// spec H2-12.2: what an entity moves or turns, its chain of up to ten moves and, flagged
// FL_MOVECHAIN_ANGLE, turns by; chainmoved runs only when it moved, with self the chained
// entity and other the mover
// spec PRULE-1.12: Hexen II's moves a chain
#[test]
fn hexen2_move_chains() {
    let source = "void() moved = { self.frags = self.frags + 1; self.enemy = other; };\n\
        void() leader = { local entity a, b; self.movetype = 8; self.velocity = '100 0 0'; \
        self.avelocity = '0 90 0'; a = spawn(); a.flags = 32768; a.chainmoved = moved; \
        self.movechain = a; b = spawn(); a.movechain = b; };\n\
        void() turner = { local entity c; self.movetype = 8; self.avelocity = '0 90 0'; \
        c = spawn(); c.flags = 32768; c.chainmoved = moved; self.movechain = c; };\n";
    let entities = [
        entity("leader", "0 0 50", ""),
        entity("turner", "0 0 50", ""),
    ]
    .concat();
    let mut run = hexen2_run(source, &entities);
    run.frames(1, 0.1).unwrap();
    let w = &run.world;
    assert_eq!(w.vector(FIRST, "origin"), [10.0, 0.0, 50.0]);
    assert_eq!(w.vector(FIRST + 1, "origin"), [10.0, 0.0, 0.0]);
    assert_eq!(w.vector(FIRST + 1, "angles"), [0.0, 9.0, 0.0]);
    assert_eq!(w.float(FIRST + 1, "frags"), 1.0);
    assert_eq!(w.entity_field(FIRST + 1, "enemy"), w.entity_value(FIRST));
    assert_eq!(w.vector(FIRST + 2, "origin"), [10.0, 0.0, 0.0]);
    assert_eq!(w.vector(FIRST + 2, "angles"), [0.0; 3]);
    assert_eq!(w.vector(FIRST + 4, "origin"), [0.0; 3]);
    assert_eq!(w.vector(FIRST + 4, "angles"), [0.0, 9.0, 0.0]);
    assert_eq!(w.float(FIRST + 4, "frags"), 0.0);
}

// spec H2-12.3: Hexen II scales a velocity longer than sv_maxvelocity down to it, keeping its
// direction, where Quake bounds each axis
// spec PRULE-1.1: Hexen II's bounds the length of the velocity
#[test]
fn hexen2_bounds_the_speed_not_each_axis() {
    let source = "void() dart = { self.movetype = 5; self.velocity = '3000 4000 0'; };\n";
    let dart = entity("dart", "-500 0 100", "");
    let mut run = hexen2_run(source, &dart);
    run.frames(1, 0.1).unwrap();
    assert_eq!(run.world.vector(FIRST, "velocity"), [1200.0, 1600.0, 0.0]);
    let mut run = run_on(&ledge(), source, &dart);
    run.frames(1, 0.1).unwrap();
    assert_eq!(run.world.vector(2, "velocity"), [2000.0, 2000.0, 0.0]);
}

// spec H2-12.4: a SOLID_PHASE missile goes through a monster, touching it, where another stops
// at it; a bouncer that starts in solid stays where it is
// spec PRULE-1.11: Hexen II's lets a phased missile through
#[test]
fn hexen2_phased_missiles_pass_monsters() {
    let source = format!(
        "void() hit = {{ self.frags = self.frags + 1; }};\n\
         void() missile = {{ self.movetype = 9; self.solid = self.health; self.touch = hit; \
         self.velocity = '1000 0 0'; setorigin(self, self.origin); }};\n\
         void() bouncer = {{ self.movetype = 11; self.solid = 5; self.touch = hit; \
         self.velocity = '1000 0 0'; setorigin(self, self.origin); }};\n\
         void() monster = {{ self.solid = 3; self.flags = 32; self.touch = hit; {PLAYER_SIZE} \
         setorigin(self, self.origin); }};\n\
         void() stuck = {{ self.movetype = 10; self.solid = 2; self.velocity = '100 0 0'; \
         setorigin(self, self.origin); }};\n"
    );
    for (solid, x, monster_touched) in [("5", -400.0, 1.0), ("2", -481.0, 1.0)] {
        let entities = [
            entity(
                "missile",
                "-500 0 100",
                &format!("\"health\" \"{solid}\"\n"),
            ),
            entity("monster", "-450 0 100", ""),
        ]
        .concat();
        let mut run = hexen2_run(&source, &entities);
        run.frames(1, 0.1).unwrap();
        let w = &run.world;
        assert!(
            (w.vector(FIRST, "origin")[0] - x).abs() < 0.1,
            "{solid}: {:?}",
            w.vector(FIRST, "origin")
        );
        assert_eq!(w.float(FIRST + 1, "frags"), monster_touched, "{solid}");
        assert!(w.float(FIRST, "frags") >= 1.0, "{solid}");
    }
    let entities = [
        entity("bouncer", "-500 0 100", ""),
        entity("monster", "-450 0 100", ""),
    ]
    .concat();
    let mut run = hexen2_run(&source, &entities);
    run.frames(1, 0.1).unwrap();
    assert_eq!(run.world.vector(FIRST, "velocity"), [1000.0, 0.0, 0.0]);
    assert!((run.world.vector(FIRST, "origin")[0] + 400.0).abs() < 0.1);
    let stuck = entity("stuck", "0 0 -50", "");
    let mut run = hexen2_run(&source, &stuck);
    run.frames(1, 0.1).unwrap();
    assert_eq!(run.world.vector(FIRST, "origin"), [0.0, 0.0, -50.0]);
}

/// `maps/b_box.bsp`: a box 16 units wide whose hull is solid below 10 units up.
fn crate_box() -> Vec<(String, Vec<u8>)> {
    let spec = MapSpec {
        planes: vec![
            plane([0.0, 0.0, 1.0], 10.0, 2),
            plane([0.0, 0.0, 1.0], 34.0, 2),
        ],
        nodes: vec![node(0, [-2, -1])],
        format: BspFormat::Hexen2,
        ..MapSpec::default()
    };
    vec![(
        "maps/b_box.bsp".to_owned(),
        bsp_file(&spec, [-8.0; 3], [8.0; 3]),
    )]
}

// spec H2-12.7: a phased bouncing missile that comes to rest on a brush entity flagged
// FL_MONSTER keeps its velocity, and bounces off one that is not
#[test]
fn hexen2_phased_missiles_rest_on_monster_brushes() {
    let source = "void() worldspawn = { precache_model(\"maps/b_box.bsp\"); };\n\
        void() block = { self.solid = 4; self.movetype = 7; setmodel(self, \"maps/b_box.bsp\"); \
        setorigin(self, self.origin); };\n\
        void() bouncer = { self.movetype = 11; self.solid = 5; \
        self.velocity = '0 0 -1000'; setorigin(self, self.origin); };\n";
    // Against a monster, a missile's box is 15 units either way (H2-11.6).
    for (flags, velocity, z) in [("32", -1000.0, 75.0), ("0", 1000.0, 60.0)] {
        let entities = [
            entity("bouncer", "300 0 100", ""),
            entity("block", "300 0 50", &format!("\"flags\" \"{flags}\"\n")),
        ]
        .concat();
        let mut run = hexen2_on(&hexen2_ledge(), source, &entities, crate_box());
        run.frames(1, 0.1).unwrap();
        let w = &run.world;
        assert_eq!(w.vector(FIRST, "velocity"), [0.0, 0.0, velocity], "{flags}");
        assert!((w.vector(FIRST, "origin")[2] - z).abs() < 0.1, "{flags}");
    }
}

/// A Hexen II pusher, the box BSP at 300 0 50, turning at `avelocity`, with a rider on it at
/// `rider_x` that runs `rider` once on the floor.
fn turntable(avelocity: &str, rider_x: &str, rider: &str) -> Running {
    let source = format!(
        "void() worldspawn = {{ precache_model(\"maps/b_box.bsp\"); }};\n\
         void() table = {{ self.solid = 4; self.movetype = 7; \
         setmodel(self, \"maps/b_box.bsp\"); setorigin(self, self.origin); \
         self.avelocity = '{avelocity}'; self.nextthink = 100; }};\n\
         void() rider = {{ self.solid = 3; self.movetype = 4; {PLAYER_SIZE} \
         setorigin(self, self.origin); droptofloor(); {rider} }};\n"
    );
    let entities = [
        entity("table", "300 0 50", ""),
        entity("rider", &format!("{rider_x} 0 200"), ""),
    ]
    .concat();
    hexen2_on(&hexen2_ledge(), &source, &entities, crate_box())
}

// spec H2-12.5: a pusher with an angular velocity turns, and what rides it is carried round
// its origin and turned on yaw with it
// spec PRULE-1.8: Hexen II's turns a pusher
#[test]
fn hexen2_turning_pushers_carry_their_riders() {
    let mut run = turntable("0 90 0", "310", "");
    assert_eq!(run.world.float(FIRST + 1, "flags"), ON_GROUND);
    let z = run.world.vector(FIRST + 1, "origin")[2];
    run.frames(1, 0.1).unwrap();
    let w = &run.world;
    assert_eq!(w.vector(FIRST, "angles"), [0.0, 9.0, 0.0]);
    assert!((w.float(FIRST, "ltime") - 0.1).abs() < 1e-6);
    let [x, y, after] = w.vector(FIRST + 1, "origin");
    // Ten units out, turned 9 degrees: 10 cos 9 and 10 sin 9.
    assert!((x - 309.877).abs() < 1e-2, "{x}");
    assert!((y - 1.564).abs() < 1e-2, "{y}");
    assert!((after - z).abs() < 1e-2, "{z} {after}");
    assert_eq!(w.vector(FIRST + 1, "angles"), [0.0, 9.0, 0.0]);
}

// spec H2-12.5: a pusher turns when any axis of its angular velocity is not zero, and leaves
// a MOVETYPE_FOLLOW entity where it is; Quake's pusher only moves
#[test]
fn hexen2_pushers_turn_on_any_axis() {
    let mut run = turntable("10 20 30", "400", "");
    run.frames(1, 0.1).unwrap();
    let [pitch, yaw, roll] = run.world.vector(FIRST, "angles");
    assert!(
        (pitch - 1.0).abs() < 1e-5 && (yaw - 2.0).abs() < 1e-5 && (roll - 3.0).abs() < 1e-5,
        "{pitch} {yaw} {roll}"
    );
    let mut run = turntable("0 90 0", "310", "self.movetype = 12;");
    let before = run.world.vector(FIRST + 1, "origin");
    let error = run.frames(1, 0.1).unwrap_err();
    assert!(
        error.to_string().contains("SV_Physics: bad movetype 12"),
        "{error}"
    );
    assert_eq!(run.world.vector(FIRST, "angles"), [0.0, 9.0, 0.0]);
    assert_eq!(run.world.vector(FIRST + 1, "origin"), before);
    let source = "void() table = { self.movetype = 7; self.velocity = '100 0 0'; \
        self.avelocity = '0 90 0'; self.nextthink = 100; };\n";
    let mut run = run_on(&ledge(), source, &entity("table", "300 0 50", ""));
    run.frames(1, 0.1).unwrap();
    assert_eq!(run.world.vector(2, "origin"), [310.0, 0.0, 50.0]);
    assert_eq!(run.world.vector(2, "angles"), [0.0; 3]);
}

// spec PHYS-3.7: a turning pusher with no brush model stays SOLID_NOT once it has pushed something
#[test]
fn hexen2_pushers_with_no_brush_model_stay_as_solid_as_they_were() {
    let source = format!(
        "void() ball = {{ self.movetype = 7; self.avelocity = '0 90 0'; self.nextthink = 100; \
         setorigin(self, self.origin); }};\n\
         void() stuck = {{ self.solid = 3; self.movetype = 4; self.flags = 512; {PLAYER_SIZE} \
         setorigin(self, self.origin); }};\n"
    );
    let entities = [
        entity("ball", "250 0 -10", ""),
        entity("stuck", "250 0 -10", ""),
    ]
    .concat();
    let mut run = hexen2_on(&hexen2_ledge(), &source, &entities, crate_box());
    run.frames(3, 0.1).unwrap();
    assert_ne!(
        run.world.vector(FIRST + 1, "angles")[1],
        0.0,
        "it was pushed"
    );
    assert_eq!(run.world.float(FIRST, "solid"), 0.0);
}

// spec H2-12.8: Hexen II's splash is misc/hith2o.wav
// spec PRULE-1.13: Hexen II's splash
#[test]
fn hexen2_splashes_with_its_own_sound() {
    let source = format!(
        "void() monster = {{ self.movetype = 4; self.solid = 3; {PLAYER_SIZE} \
         setorigin(self, self.origin); }};\n"
    );
    let spec = MapSpec {
        format: BspFormat::Hexen2,
        ..pool()
    };
    let mut run = hexen2_on(&spec, &source, &entity("monster", "0 0 60", ""), Vec::new());
    run.frames(10, 0.1).unwrap();
    let sounds = run.world.take_sounds();
    let splashes = sounds
        .iter()
        .filter(|s| s.sample == "misc/hith2o.wav")
        .count();
    assert_eq!(splashes, 1, "{sounds:?}");
}

// spec H2-12.9: Hexen II lands with fx/thngland.wav, and a monster lands without it
// spec PRULE-1.13: Hexen II's landing
#[test]
fn hexen2_lands_with_its_own_sound() {
    let source = format!(
        "void() thing = {{ self.movetype = 4; self.solid = 3; {PLAYER_SIZE} \
         setorigin(self, self.origin); }};\n"
    );
    let entities = [
        entity("thing", "50 0 100", ""),
        entity("thing", "-50 0 100", "\"flags\" \"32\"\n"),
    ]
    .concat();
    let mut run = hexen2_run(&source, &entities);
    run.frames(10, 0.1).unwrap();
    assert_eq!(run.world.float(FIRST, "flags"), ON_GROUND);
    let sounds = run.world.take_sounds();
    let landed = |n| {
        sounds
            .iter()
            .any(|s| s.sample == "fx/thngland.wav" && s.entity == n)
    };
    assert!(landed(FIRST), "{sounds:?}");
    assert!(!landed(FIRST + 1), "{sounds:?}");
    assert!(!sounds.iter().any(|s| s.sample == "demon/dland2.wav"));
}

// spec H2-11.4: a trigger in the clipping list stops the server, naming its classname
#[test]
fn hexen2_names_a_trigger_in_the_clip_list() {
    let source = format!(
        "void() snare = {{ self.solid = 2; {PLAYER_SIZE} setorigin(self, self.origin); \
         self.solid = 1; }};\n\
         void() trace = {{ traceline('-100 0 50', '100 0 50', 0, self); }};\n\
         void() tracer = {{ self.think = trace; self.nextthink = 0.05; }};\n"
    );
    let entities = [entity("snare", "0 0 50", ""), entity("tracer", "0 0 0", "")].concat();
    let error = hexen2_run(&source, &entities).frames(1, 0.1).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Trigger in clipping list (snare)"),
        "{error}"
    );
}

/// A Hexen II player on the ledge, put in at 0 0 100 with movetype `movetype`, and `pre` run
/// before each of its moves.
fn hexen2_player(movetype: &str, pre: &str) -> Running {
    let source = format!(
        "void() PutClientInServer = {{ self.health = 100; self.solid = 3; \
         self.movetype = {movetype}; {PLAYER_SIZE} setorigin(self, '0 0 100'); }};\n\
         void() PlayerPreThink = {{ {pre} }};\n"
    );
    let mut run = hexen2_run(&source, "");
    run.connect();
    run
}

// spec H2-12.6: a flying player is on the ground; slow, it hovers, turning back at 6 either
// way by 0.4; fast, it slows by a tenth of sv_player's vertical speed; a bad movetype names
// SV_Physics_Client
// spec PRULE-1.9: Hexen II's adds to a flying player's move
#[test]
fn hexen2_flying_players_hover() {
    let mut run = hexen2_player("5", "self.velocity = '0 0 4'; self.hoverz = 0;");
    super::moved(&mut run, crate::UserCmd::default(), 1, 0.1);
    let w = &run.world;
    assert_eq!(w.float(P, "flags"), ON_GROUND);
    assert_eq!(w.vector(P, "velocity")[2], 4.0);
    let mut run = hexen2_player("14", "self.velocity = '0 0 4'; self.hoverz = 3;");
    super::moved(&mut run, crate::UserCmd::default(), 1, 0.1);
    let w = &run.world;
    assert_eq!(w.float(P, "hoverz"), -0.4);
    assert!((w.vector(P, "velocity")[2] - 6.6).abs() < 1e-5);
    let mut run = hexen2_player("5", "self.velocity = '0 0 -4'; self.hoverz = -3;");
    super::moved(&mut run, crate::UserCmd::default(), 1, 0.1);
    let w = &run.world;
    assert_eq!(w.float(P, "hoverz"), 0.4);
    assert!((w.vector(P, "velocity")[2] + 6.6).abs() < 1e-5);
    let mut run = hexen2_player("5", "self.velocity = '0 0 100';");
    super::moved(&mut run, crate::UserCmd::default(), 1, 0.1);
    assert_eq!(run.world.vector(P, "velocity")[2], 90.0);
    let mut run = hexen2_player("7", "");
    run.world
        .set_command(crate::ClientId::FIRST, crate::UserCmd::default());
    let error = run.frames(1, 0.1).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("SV_Physics_Client: bad movetype 7"),
        "{error}"
    );
}

// spec H2-12.6: Hexen II reads sv_nostep truncated, so 0.5 still steps up where Quake does
// not; Quake has no flying or swimming client
#[test]
fn hexen2_steps_unless_nostep_is_whole() {
    let source = format!(
        "void(string var, string val) cvar_set = #72;\n\
         void() PutClientInServer = {{ self.health = 100; self.solid = 3; \
         self.movetype = 3; {PLAYER_SIZE} setorigin(self, '130 0 8'); \
         cvar_set(\"sv_nostep\", \"0.5\"); }};\n\
         void() PlayerPreThink = {{ self.velocity = '-200 0 0'; self.flags = 512; }};\n"
    );
    let step = MapSpec {
        format: BspFormat::Hexen2,
        ..ledge_over(16.0)
    };
    let mut run = hexen2_on(&step, &source, "", Vec::new());
    run.connect();
    super::moved(&mut run, crate::UserCmd::default(), 2, 0.1);
    let [x, _, z] = run.world.vector(P, "origin");
    assert!(x < 116.0 && (z - 24.0).abs() < 0.1, "{x} {z}");
    let mut run = super::player(
        &ledge_over(16.0),
        "setorigin(self, '130 0 8'); cvar_set(\"sv_nostep\", \"0.5\");",
        "self.velocity = '-200 0 0'; self.flags = 512;",
        "void(string var, string val) cvar_set = #72;\n",
    );
    super::moved(&mut run, crate::UserCmd::default(), 2, 0.1);
    let [x, _, z] = run.world.vector(P, "origin");
    assert!(x >= 116.0 && (z - 8.0).abs() < 0.1, "{x} {z}");
    let mut run = super::player(&ledge(), "self.movetype = 14;", "", "");
    run.world
        .set_command(crate::ClientId::FIRST, crate::UserCmd::default());
    let error = run.frames(1, 0.1).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("SV_Physics_client: bad movetype 14"),
        "{error}"
    );
}

// spec H2-13.2: a Hexen II baseline is svc_spawnbaseline with the model as a short, then the
// frame, colormap, skin, scale, drawflags and abslight bytes; a client's slot has model 0
// and its own colormap
// spec H2-13.1: the coordinates and angles round as uHexen2's writers do
#[test]
fn hexen2_baselines_carry_the_look() {
    let source = "void() worldspawn = { precache_model(\"maps/b_box.bsp\"); };\n\
        void() thing = { setmodel(self, \"maps/b_box.bsp\"); };\n";
    let keys = "\"angles\" \"0 90 0\"\n\"frame\" \"258\"\n\"skin\" \"1\"\n\"scale\" \"1.5\"\n\
        \"drawflags\" \"3\"\n\"abslight\" \"0.5\"\n";
    let bytes = bsp_file(&MapSpec::default(), [-8.0; 3], [8.0; 3]);
    let mut run = hexen2_on(
        &hexen2_ledge(),
        source,
        &entity("thing", "0.0625 0 -1", keys),
        vec![("maps/b_box.bsp".to_owned(), bytes)],
    );
    run.connect();
    let signon = run.world.server.messages.signon.bytes().to_vec();
    let thing = signon
        .windows(3)
        .position(|w| w == [22, 32, 0])
        .expect("the thing's baseline");
    let [_, _, _, model_lo, model_hi, rest @ ..] = &signon[thing..] else {
        panic!("short baseline");
    };
    assert_ne!([*model_lo, *model_hi], [0, 0]);
    // frame 258 kept to its low byte, colormap 0, skin 1, scale 150, drawflags 3, abslight
    // 127; then x 0.0625 rounded to 1, angle 0; y 0, angle 64; z -1 is -8, angle 0.
    assert_eq!(
        rest[..15],
        [2, 0, 1, 150, 3, 127, 1, 0, 0, 0, 0, 64, 0xf8, 0xff, 0][..]
    );
    let client = signon
        .windows(3)
        .position(|w| w == [22, 1, 0])
        .expect("the client's baseline");
    assert_eq!(signon[client + 3..client + 7], [0, 0, 0, 1]);
}

// spec H2-13.3: a new Hexen II client's parms are zeros and no SetNewParms runs; its spawn
// sets no colormap; a level change runs no SetChangeParms and keeps the parms; a player whose
// stats were restored keeps its edict and runs no entry point
#[test]
fn hexen2_clients_keep_their_parms() {
    let source = "void() SetNewParms = { parm1 = 5; };\n\
        void() SetChangeParms = { parm1 = 9; };\n\
        void() ClientConnect = { self.frags = parm1 + 1; };\n\
        void() PutClientInServer = { self.health = 100; };\n";
    let mut run = hexen2_run(source, "");
    run.connect();
    assert_eq!(run.world.float(P, "frags"), 1.0);
    assert_eq!(run.world.float(P, "colormap"), 0.0);
    let progs = qc_progs::Progs::read_with(&run.progs, qc_progs::ReadOptions::UNCHECKED).unwrap();
    let parms = run.world.save_spawn_parms(&progs).unwrap();
    assert_eq!(parms.parms(), [0.0; 16]);
    let mut run = hexen2_run(source, "");
    run.world.set_float_field(P, "stats_restored", 1.0);
    run.world.set_float_field(P, "health", 7.0);
    run.connect();
    assert_eq!(run.world.float(P, "frags"), 0.0);
    assert_eq!(run.world.float(P, "health"), 7.0);
}

/// A Hexen II world loaded with the settings `settings`: its world's `frags`, `health` and
/// `armorvalue` hold the `deathmatch`, `coop` and `randomclass` globals, and its `max_health` the
/// count of the four things that spawned, flagged not for the Paladin, not for the Crusader,
/// not on easy and not on medium.
fn hexen2_loaded(settings: &[(&str, &str)]) -> Running {
    let source = "void() worldspawn = { self.frags = deathmatch; self.health = coop; \
        self.armorvalue = randomclass; };\n\
        void() thing = { world.max_health = world.max_health + 1; };\n";
    let entities = ["256", "512", "4096", "8192"]
        .map(|flags| entity("thing", "0 0 0", &format!("\"spawnflags\" \"{flags}\"\n")))
        .concat();
    let options = LoadOptions {
        settings: settings
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        ..LoadOptions::default()
    };
    hexen2_with(&hexen2_ledge(), source, &entities, Vec::new(), options)
}

// spec H2-20.4: Hexen II's GL client registers gl_colored_dynamic_lights and
// gl_extra_dynamic_lights, 0 by default, and archives them after id's
// spec H2-22.4: and r_wateralpha, 0.33 by default, archived
// spec H2-22.9: and gl_playermip, 0 by default, not archived
// spec H2-22.11: and gl_glows, gl_other_glows and gl_missile_glows, 0, 0 and 1, archived
// spec H2-23.8: and the status bar's dm_mode 1, sbtrans 0 and dmtrans 0, archived, and
// barspeed 5, not archived
// spec H2-25.14: and crosshaircolor 75, archived with cl_crossx and cl_crossy
// spec H2-26.10: and bgmtype "cd", archived
// spec H2-27.14: and the options' bgm_extmusic 1 and _enable_mouse 1, archived, and
// chase_active 0, not archived
#[test]
fn hexen2_registers_its_light_settings() {
    let run = hexen2_loaded(&[("gl_extra_dynamic_lights", "1")]);
    let w = &run.world;
    assert_eq!(w.setting("gl_colored_dynamic_lights"), Some(0.0));
    assert_eq!(w.setting("gl_extra_dynamic_lights"), Some(1.0));
    assert_eq!(w.setting("r_wateralpha"), Some(0.33));
    assert_eq!(w.setting("gl_playermip"), Some(0.0));
    assert_eq!(w.setting("gl_glows"), Some(0.0));
    assert_eq!(w.setting("gl_other_glows"), Some(0.0));
    assert_eq!(w.setting("gl_missile_glows"), Some(1.0));
    assert_eq!(w.setting("dm_mode"), Some(1.0));
    assert_eq!(w.setting("sbtrans"), Some(0.0));
    assert_eq!(w.setting("dmtrans"), Some(0.0));
    assert_eq!(w.setting("barspeed"), Some(5.0));
    assert_eq!(w.setting("crosshaircolor"), Some(75.0));
    assert_eq!(w.setting_text("bgmtype"), Some("cd"));
    assert_eq!(w.setting("bgm_extmusic"), Some(1.0));
    assert_eq!(w.setting("_enable_mouse"), Some(1.0));
    assert_eq!(w.setting("chase_active"), Some(0.0));
    let text = w.archived_settings();
    assert!(
        text.ends_with(
            "gl_colored_dynamic_lights \"0\"\ngl_extra_dynamic_lights \"1\"\nr_wateralpha \"0.33\"\n\
             gl_glows \"0\"\ngl_other_glows \"0\"\ngl_missile_glows \"1\"\n\
             dm_mode \"1\"\nsbtrans \"0\"\ndmtrans \"0\"\n\
             cl_crossx \"0\"\ncl_crossy \"0\"\ncrosshaircolor \"75\"\nbgmtype \"cd\"\n\
             bgm_extmusic \"1\"\n_enable_mouse \"1\"\n"
        ),
        "{text}"
    );
}

// spec H2-23.8: Hexen II's console runs the status bar's commands as the client's, by name
// and without case, and lists them for completion
// spec H2-24.4: and +infoplaque and -infoplaque
// spec H2-27.5: and menu_class, which opens the class menu alone
#[test]
fn hexen2_runs_the_bars_commands() {
    use crate::world::{BarCommand, ClientCommand};
    let mut run = hexen2_loaded(&[]);
    let progs = qc_progs::Progs::read_with(&run.progs, qc_progs::ReadOptions::UNCHECKED).unwrap();
    for (name, command) in ClientCommand::HEXEN2 {
        run.world
            .console(&format!("{}\n", name.to_ascii_uppercase()));
        run.world.execute_console(&progs);
        assert_eq!(run.world.take_client_commands(), [command], "{name}");
    }
    assert_eq!(
        ClientCommand::HEXEN2.map(|(name, _)| name),
        [
            "+showinfo",
            "-showinfo",
            "+showdm",
            "-showdm",
            "invleft",
            "invright",
            "invuse",
            "invdrop",
            "invoff",
            "toggle_dm",
            "+infoplaque",
            "-infoplaque",
            "menu_class",
        ]
    );
    assert_eq!(run.world.complete("toggle_").as_deref(), Some("toggle_dm"));
    // spec H2-17.7: `+crouch` and `-crouch` hold Hexen II's crouch button, for a key
    use crate::input::Button;
    run.world.console("+CROUCH 32; -crouch\n");
    run.world.execute_console(&progs);
    assert_eq!(
        run.world.take_client_commands(),
        [
            ClientCommand::Press(Button::Crouch, Some(32)),
            ClientCommand::Release(Button::Crouch, None),
        ]
    );
    assert_eq!(run.world.complete("+crou").as_deref(), Some("+crouch"));
    assert!(matches!(
        ClientCommand::HEXEN2[0].1,
        ClientCommand::Bar(BarCommand::ShowInfo)
    ));
}

// spec H2-13.19: the mission pack's progs, which has the cl_playerclass global, reads the
// _cl_playerclass setting in it before worldspawn runs; 1.11's progs, which has not, loads as
// before
#[test]
fn hexen2_writes_the_playerclass_global() {
    let source = "void() worldspawn = { self.frags = cl_playerclass; };\n";
    let options = |class: &str| LoadOptions {
        settings: std::iter::once(("_cl_playerclass".to_owned(), class.to_owned())).collect(),
        ..LoadOptions::default()
    };
    let v112 = |options| {
        let progs = super::compile_hexen2_as(
            SystemDefs::HEXEN2_V112,
            qc_progs::H2_PROGS_V112_CRC,
            &format!("{H2_BUILTINS}{source}"),
        );
        running_from(&hexen2_ledge(), progs, "", Vec::new(), options)
    };
    assert_eq!(v112(options("3")).world.float(0, "frags"), 3.0);
    let run = v112(LoadOptions::default());
    assert_eq!(
        run.world.float(0, "frags"),
        run.world.setting("_cl_playerclass").unwrap(),
        "the setting's default"
    );
    let without = "void() worldspawn = { self.frags = 5; };\n";
    let run = hexen2_with(&hexen2_ledge(), without, "", Vec::new(), options("3"));
    assert_eq!(run.world.float(0, "frags"), 5.0);
}

// spec H2-13.8: Hexen II's skill is the setting truncated, its coop and deathmatch read as
// integers, only one of the two globals set; single player drops the local class's entities;
// randomclass is a global
// spec H2-13.7: Hexen II's server registers its own settings, sv_maxspeed 640 among them
#[test]
fn hexen2_loads_by_class_and_skill() {
    let run = hexen2_loaded(&[("skill", "1.9"), ("randomclass", "1")]);
    let w = &run.world;
    // Paladin by default, skill 1: the Crusader's and the easy thing spawn.
    assert_eq!(w.float(0, "max_health"), 2.0);
    assert_eq!(w.setting("skill"), Some(1.0));
    assert_eq!(w.float(0, "armorvalue"), 1.0);
    assert_eq!(w.setting("sv_maxspeed"), Some(640.0));
    assert_eq!(w.setting("sv_flypitch"), Some(20.0));
    assert_eq!(w.setting("_cl_playerclass"), Some(1.0));
    let run = hexen2_loaded(&[("skill", "0"), ("_cl_playerclass", "2")]);
    assert_eq!(
        run.world.float(0, "max_health"),
        2.0,
        "the Paladin's and the medium thing"
    );
    let run = hexen2_loaded(&[("skill", "7")]);
    assert_eq!(run.world.setting("skill"), Some(4.0));
    let run = hexen2_loaded(&[("coop", "1"), ("deathmatch", "1")]);
    let w = &run.world;
    assert_eq!((w.float(0, "frags"), w.float(0, "health")), (0.0, 1.0));
    assert_eq!(w.setting("deathmatch"), Some(0.0));
    assert_eq!(
        w.float(0, "max_health"),
        3.0,
        "no class in coop, and not the medium thing"
    );
    let run = hexen2_loaded(&[("coop", "0.5"), ("deathmatch", "2")]);
    let w = &run.world;
    assert_eq!((w.float(0, "frags"), w.float(0, "health")), (2.0, 0.0));
    assert_eq!(w.setting("coop"), Some(0.5));
}

/// The monster movement builtins at Hexen II's numbers (H2-14), and the field a chaser reads to
/// hunt its goal.
const H2_MOVERS: &str = "\
float(float yaw, float dist, float set_trace) walkmove = #32;
float(float dist) movetogoal = #67;
float(float x, float y, float z, float set_trace) movestep = #82;
float(entity e) checkbottom = #40;
void(vector v1, vector v2, vector mins, vector maxs, float nomonsters, entity forent) \
tracearea = #33;
vector(entity e, vector shot_org, float speed) aim = #44;
float() random = #7;
void(string var, string val) cvar_set = #72;
entity marker;
.float hunting;
";

/// Hexen II's progs of [`H2_MOVERS`] and `source` on `spec`.
fn hexen2_movers(spec: &MapSpec, source: &str, entities: &str) -> Running {
    hexen2_on(
        &MapSpec {
            format: BspFormat::Hexen2,
            ..spec.clone()
        },
        &format!("{H2_MOVERS}{source}"),
        entities,
        Vec::new(),
    )
}

/// A flyer at `origin` with `flags` that walks 10 east with `walkmove`, its enemy at
/// `enemy`; its `frags` is what `walkmove` returned.
fn hexen2_flyer(origin: &str, flags: &str, enemy: &str) -> Running {
    let source = format!(
        "void() mark = {{ marker = self; }};\n\
         void() flyer = {{ {PLAYER_SIZE} self.enemy = marker; setorigin(self, self.origin); \
         self.frags = walkmove(0, 10, 0); }};\n"
    );
    let entities = [
        entity("mark", enemy, ""),
        entity("flyer", origin, &format!("\"flags\" \"{flags}\"\n")),
    ]
    .concat();
    hexen2_movers(&ledge(), &source, &entities)
}

// spec H2-14.2: a flyer with FL_HUNTFACE or FL_NOZ steps as a walker, so over no floor it
// does not move; Hexen II's walkmove does not bend toward the enemy
// spec H2-14.6: walkmove steps with no bend toward the enemy
#[test]
fn hexen2_flyers_that_hunt_the_face_or_keep_their_height_walk() {
    for flags in ["65537", "131073"] {
        let run = hexen2_flyer("50 0 100", flags, "0 0 0");
        assert_eq!(run.world.float(FIRST + 1, "frags"), 0.0, "{flags}");
        assert_eq!(run.world.vector(FIRST + 1, "origin"), [50.0, 0.0, 100.0]);
    }
    let run = hexen2_flyer("50 0 141", "1", "0 0 100");
    assert_eq!(run.world.float(FIRST + 1, "frags"), 1.0);
    assert_eq!(run.world.vector(FIRST + 1, "origin"), [60.0, 0.0, 141.0]);
    assert_eq!(run.world.vector(FIRST + 1, "absmin")[0], 43.0, "relinked");
}

/// A swimmer in the pool at `height` that chases with `movetogoal`, flagged to write the
/// trace globals, its enemy and goal above it at 100; its `movedir` is `trace_endpos`.
fn hexen2_swimmer(height: &str) -> Running {
    let source = format!(
        "void() mark = {{ marker = self; }};\n\
         void() swimmer = {{ {PLAYER_SIZE} self.enemy = marker; self.goalentity = marker; \
         self.yaw_speed = 360; setorigin(self, self.origin); trace_endpos = '1 2 3'; \
         self.frags = movetogoal(10); self.movedir = trace_endpos; }};\n"
    );
    let entities = [
        entity("mark", "500 0 100", ""),
        entity(
            "swimmer",
            &format!("50 0 {height}"),
            "\"flags\" \"262146\"\n\"ideal_yaw\" \"0\"\n",
        ),
    ]
    .concat();
    hexen2_movers(&pool(), &source, &entities)
}

// spec H2-14.2: a swimmer whose bend toward its enemy would leave the water keeps its height,
// and one whose bend stays in the water takes it
// spec H2-14.4: a chase step of a monster with FL_SET_TRACE writes the trace globals
// spec H2-14.3: each trace of the step writes them
#[test]
fn hexen2_swimmers_keep_to_the_water() {
    let run = hexen2_swimmer("35");
    assert_eq!(run.world.float(FIRST + 1, "frags"), 1.0);
    assert_eq!(run.world.vector(FIRST + 1, "origin"), [60.0, 0.0, 35.0]);
    assert_eq!(run.world.vector(FIRST + 1, "movedir"), [60.0, 0.0, 35.0]);
    let run = hexen2_swimmer("25");
    assert_eq!(run.world.vector(FIRST + 1, "origin"), [60.0, 0.0, 33.0]);
    assert_eq!(run.world.vector(FIRST + 1, "movedir"), [60.0, 0.0, 33.0]);
}

// spec H2-14.3: walkmove's set_trace writes the trace globals of its step; one that truncates
// to 0 leaves them
// spec H2-14.6: movestep steps self by the vector without relinking it and returns an int
#[test]
fn hexen2_steps_write_the_trace_when_asked() {
    let source = format!(
        "void() walker = {{ {PLAYER_SIZE} setorigin(self, self.origin); droptofloor(); \
         trace_fraction = 7; walkmove(0, 10, 0.5); self.armorvalue = trace_fraction; \
         walkmove(0, 10, 1); self.health = trace_fraction; self.max_health = trace_endpos_z; \
         self.frags = movestep(10, 0, 0, 0); trace_fraction = 7; movestep(10, 0, 0, 1); \
         self.experience = trace_fraction; }};\n"
    );
    let run = hexen2_movers(&ledge(), &source, &entity("walker", "20 0 30", ""));
    let w = &run.world;
    assert_eq!(w.float(FIRST, "armorvalue"), 7.0);
    let fraction = w.float(FIRST, "health");
    assert!(fraction > 0.0 && fraction < 1.0, "{fraction}");
    assert!((w.float(FIRST, "max_health") - 24.031_25).abs() < 1e-3);
    assert_eq!(w.float(FIRST, "frags").to_bits(), 1);
    // The second movestep traced the world, which the first did not link.
    let traced = w.float(FIRST, "experience");
    assert!(traced > 0.0 && traced < 1.0, "{traced}");
    assert_eq!(w.vector(FIRST, "origin")[0], 60.0);
    // Linked after the second walkmove, at 40, not after movestep.
    assert_eq!(w.vector(FIRST, "absmin")[0], 23.0);
}

// spec H2-14.1: traceline, tracearea and checkbottom trace with the entity's hull 0, put back
// after, so the world is clipped with the hull the trace's box picks
// spec H2-14.7: tracearea traces its box from v1 to v2 into the trace globals
#[test]
fn hexen2_traces_clear_the_hull() {
    let source = format!(
        "void() tracer = {{ self.hull = 2; \
         traceline('0 0 100', '0 0 -100', 0, self); self.max_health = trace_endpos_z; \
         tracearea('0 0 100', '0 0 -100', '-16 -16 -24', '16 16 32', 0, self); \
         self.movedir = trace_endpos; {PLAYER_SIZE} setorigin(self, '50 0 64'); \
         self.frags = checkbottom(self); }};\n"
    );
    let run = hexen2_movers(&ledge(), &source, &entity("tracer", "0 0 0", ""));
    let w = &run.world;
    assert!((w.float(FIRST, "max_health") - 0.031_25).abs() < 1e-3);
    let [x, y, z] = w.vector(FIRST, "movedir");
    assert!((x, y) == (0.0, 0.0) && (z - 24.031_25).abs() < 1e-3, "{z}");
    // 40 above the floor: hull 1 would find the floor at 24 within 36.
    assert_eq!(w.float(FIRST, "frags"), 0.0);
    assert_eq!(w.float(FIRST, "hull"), 2.0);
}

/// The ledge turned round: a floor at z = 0 for x from 100, whose wall faces the pit west of
/// it. The player's hull meets the wall at x = 84.
fn ledge_facing_west() -> MapSpec {
    let mut spec = hexen2_ledge();
    spec.planes[3] = plane([1.0, 0.0, 0.0], 84.0, 0);
    for children in [&mut spec.nodes[0].children, &mut spec.clipnodes[0].children] {
        children.swap(0, 1);
    }
    spec
}

// spec H2-14.1: a line from inside the player traces the world as a point, so it meets a wall
// where the wall is, not where the player's box would stop
#[test]
fn hexen2_lines_past_the_player_trace_as_a_point() {
    let source = "void() PutClientInServer = { self.health = 100; self.hull = 2; };\n";
    let mut run = hexen2_on(&ledge_facing_west(), source, "", Vec::new());
    run.connect();
    let bytes = run.progs.clone();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::Hexen2)).unwrap();
    let (from, to) = ([0.0, 0.0, -10.0], [200.0, 0.0, -10.0]);
    for hit in [
        run.world
            .sight_line(&progs, Vec3::from(from), Vec3::from(to))
            .unwrap(),
        run.world
            .trace_line(&progs, Vec3::from(from), Vec3::from(to))
            .unwrap(),
    ] {
        let [x, _, _] = hit.point.unwrap().get();
        assert!((x - 100.0).abs() < 0.1, "{x}");
    }
    assert_eq!(run.world.float(P, "hull"), 2.0, "put back");
}

/// A shooter at the origin aiming east from `shot` at a target at (200, 40, 50) whose
/// `takedamage` is `takedamage`, both on team 1 under `teamplay`; its `movedir` is the aim.
fn hexen2_aim(shot: &str, takedamage: &str, teamplay: &str) -> [f32; 3] {
    hexen2_aim_at("200 40 50", shot, takedamage, teamplay)
}

/// [`hexen2_aim`] with the target at `target`.
fn hexen2_aim_at(target: &str, shot: &str, takedamage: &str, teamplay: &str) -> [f32; 3] {
    let source = format!(
        "void() victim = {{ self.solid = 3; self.takedamage = {takedamage}; self.team = 1; \
         {PLAYER_SIZE} setorigin(self, self.origin); }};\n\
         void() shooter = {{ cvar_set(\"teamplay\", \"{teamplay}\"); self.team = 1; \
         v_forward = '1 0 0'; self.movedir = aim(self, '{shot}', 1000); }};\n"
    );
    let entities = [entity("victim", target, ""), entity("shooter", "0 0 0", "")].concat();
    hexen2_movers(&ledge(), &source, &entities)
        .world
        .vector(FIRST + 1, "movedir")
}

// spec H2-14.8: aim shoots from its second argument at DAMAGE_YES, 1, aiming at the target's
// middle height, with teamplay truncated
#[test]
fn hexen2_aims_from_the_shot() {
    let toward = |[x, y, z]: [f32; 3]| {
        let length = (x * x + y * y + z * z).sqrt();
        [x / length, y / length, z / length]
    };
    let near =
        |got: [f32; 3], want: [f32; 3]| got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-5);
    // Straight ahead: v_forward.
    assert_eq!(
        hexen2_aim_at("200 0 50", "0 0 40", "1", "0"),
        [1.0, 0.0, 0.0]
    );
    // From (0, 0, 40): to (200, 40, 66), straightened to (200, 0, 26).
    let got = hexen2_aim("0 0 40", "1", "0");
    assert!(near(got, toward([200.0, 0.0, 26.0])), "{got:?}");
    let got = hexen2_aim("0 0 10", "1", "0");
    assert!(near(got, toward([200.0, 0.0, 56.0])), "{got:?}");
    // Quake's DAMAGE_AIM is not aimed at.
    assert_eq!(hexen2_aim("0 0 40", "2", "0"), [1.0, 0.0, 0.0]);
    // A teammate under teamplay 1 is not; under 0.5, truncated to 0, it is.
    assert_eq!(hexen2_aim("0 0 40", "1", "1"), [1.0, 0.0, 0.0]);
    let got = hexen2_aim("0 0 40", "1", "0.5");
    assert!(near(got, toward([200.0, 0.0, 26.0])), "{got:?}");
}

/// A chaser at (-50, 50) facing north toward a goal at `goal`, after `skip` draws; `flags`
/// on the chaser, and its `frags` what `movetogoal` returned.
fn hexen2_chase(skip: usize, goal: &str, keys: &str) -> Running {
    let source = format!(
        "void() worldspawn = {{ local float i; i = 0; while (i < {skip}) {{ random(); \
         i = i + 1; }} }};\n\
         void() goal = {{ {PLAYER_SIZE} setorigin(self, self.origin); marker = self; }};\n\
         void() chaser = {{ {PLAYER_SIZE} setorigin(self, self.origin); droptofloor(); \
         self.goalentity = marker; if (self.hunting) self.enemy = marker; \
         trace_plane_normal = '1 2 3'; self.frags = 7; self.frags = movetogoal(10); \
         self.movedir = trace_plane_normal; }};\n"
    );
    let keys = format!("\"ideal_yaw\" \"90\"\n\"yaw_speed\" \"360\"\n{keys}");
    let entities = [
        entity("goal", goal, ""),
        entity("chaser", "-50 50 30", &keys),
    ]
    .concat();
    hexen2_movers(&ledge(), &source, &entities)
}

// spec H2-14.5: movetogoal clears trace_plane_normal and returns 1 for a step taken, 0 when
// the goal is close enough or the monster is off the ground; it steps toward ideal_yaw before
// drawing, so a draw of 1 turns the chase after the step
#[test]
fn hexen2_chasers_step_before_they_draw() {
    let w = hexen2_chase(0, "-50 150 30", "").world;
    assert_eq!(w.float(FIRST + 1, "frags"), 1.0);
    assert_eq!(w.vector(FIRST + 1, "movedir"), [0.0; 3]);
    assert_eq!(w.vector(FIRST + 1, "origin")[1], 60.0);
    // The draw is 1: Quake turns east without the step north; Hexen II steps north first.
    let skip = super::skip_where(|d| d & 3 == 1, |_| true);
    let w = hexen2_chase(skip, "100 50 30", "").world;
    let [x, y, _] = w.vector(FIRST + 1, "origin");
    assert_eq!((x, y), (-40.0, 60.0));
    // Within 10 of the goal, with an enemy: 0.
    let w = hexen2_chase(0, "-50 75 30", "\"hunting\" \"1\"\n").world;
    assert_eq!(w.float(FIRST + 1, "frags"), 0.0);
    assert_eq!(w.vector(FIRST + 1, "origin")[1], 50.0);
}

/// A flyer at (50, 0, `height`) that chases a goal east at (500, 0, `enemy`), its enemy.
fn hexen2_chasing_flyer(height: f32, enemy: f32) -> [f32; 3] {
    let source = format!(
        "void() mark = {{ marker = self; }};\n\
         void() flyer = {{ {PLAYER_SIZE} self.enemy = marker; self.goalentity = marker; \
         self.yaw_speed = 360; setorigin(self, self.origin); self.frags = movetogoal(10); }};\n"
    );
    let entities = [
        entity("mark", &format!("500 0 {enemy}"), ""),
        entity(
            "flyer",
            &format!("50 0 {height}"),
            "\"flags\" \"1\"\n\"ideal_yaw\" \"0\"\n",
        ),
    ]
    .concat();
    hexen2_movers(&ledge(), &source, &entities)
        .world
        .vector(FIRST + 1, "origin")
}

// spec H2-14.2: a chasing flyer bends 8 toward its enemy above 40 and below 30, and a first
// try that hits is tried again without it
#[test]
fn hexen2_chasing_flyers_bend_toward_their_enemy() {
    assert_eq!(hexen2_chasing_flyer(141.0, 100.0), [60.0, 0.0, 133.0]);
    assert_eq!(hexen2_chasing_flyer(140.0, 100.0), [60.0, 0.0, 140.0]);
    assert_eq!(hexen2_chasing_flyer(130.0, 100.0), [60.0, 0.0, 130.0]);
    assert_eq!(hexen2_chasing_flyer(129.0, 100.0), [60.0, 0.0, 137.0]);
    // 8 lower would be in the floor: the second try keeps the height.
    assert_eq!(hexen2_chasing_flyer(30.0, -100.0), [60.0, 0.0, 30.0]);
}

// spec H2-4.1: tracearea and movestep are Hexen II's; Quake's 33 and 82 are no builtin
#[test]
fn quake_has_no_tracearea_or_movestep() {
    let fixme = ErrorKind::Builtin {
        message: "unimplemented bulitin".into(),
    };
    for (number, kind) in [(33, fixme), (82, ErrorKind::BadBuiltin)] {
        let source = format!(
            "void() f = #{number};\nvoid() call_it = {{ f(); }};\n\
             void() caller = {{ self.nextthink = time + 0.05; self.think = call_it; }};\n"
        );
        let mut run = run_on(&ledge(), &source, &entity("caller", "0 0 0", ""));
        assert!(
            matches!(run.frames(1, 0.1), Err(WorldError::Frame(error)) if error.kind == kind),
            "{number}"
        );
    }
}

/// An alias model of one frame whose two vertices sit at (-8, -8, 0) and (8, 24, 40): scale 1,
/// scale_origin (-8, -8, 0) (MDL-1, MDL-5).
pub(super) fn two_vertex_model() -> Vec<u8> {
    let mut out = b"IDPO".to_vec();
    out.extend(6_i32.to_le_bytes());
    for v in [1.0_f32, 1.0, 1.0, -8.0, -8.0, 0.0, 10.0, 0.0, 0.0, 22.0] {
        out.extend(v.to_le_bytes());
    }
    // numskins, skinwidth, skinheight, numverts, numtris, numframes, synctype, flags.
    for v in [1_i32, 4, 1, 2, 1, 1, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    out.extend(11.0_f32.to_le_bytes());
    out.extend(0_i32.to_le_bytes());
    out.extend([0; 4]);
    // Two texture coordinates, then one triangle.
    for v in [0_i32, 0, 0, 0, 1, 0, 1, 0, 1, 1] {
        out.extend(v.to_le_bytes());
    }
    out.extend(0_i32.to_le_bytes());
    out.extend([0, 0, 0, 0, 16, 32, 40, 0]);
    out.extend(*b"frame\0\0\0\0\0\0\0\0\0\0\0");
    out.extend([0, 0, 0, 0, 16, 32, 40, 0]);
    out
}

// spec H2-10.5: the listen game sizes an alias model's entity by its vertices widened by 10,
// for a model precached and for a puzzle model setpuzzlemodel adds, where Quake's is 16 each way
#[test]
fn hexen2_alias_models_are_sized_by_their_frames() {
    let source = "void(entity e, string name) setpuzzlemodel = #87;\n\
        void() worldspawn = { precache_model(\"models/t.mdl\"); };\n\
        void() thing = { setmodel(self, \"models/t.mdl\"); };\n\
        void() key = { setpuzzlemodel(self, \"key\"); };\n";
    let entities = [entity("thing", "0 0 0", ""), entity("key", "0 0 0", "")].concat();
    let files = vec![
        ("models/t.mdl".to_owned(), two_vertex_model()),
        ("models/puzzle/key.mdl".to_owned(), two_vertex_model()),
    ];
    let run = hexen2_on(&hexen2_ledge(), source, &entities, files);
    for n in [FIRST, FIRST + 1] {
        assert_eq!(run.world.vector(n, "mins"), [-18.0, -18.0, -10.0], "{n}");
        assert_eq!(run.world.vector(n, "maxs"), [18.0, 34.0, 50.0], "{n}");
    }
}

// spec PRULE-1.19: a slide with no velocity ends before it traces, so nothing blocks an entity that
// is all in solid; QuakeWorld's traces, and is blocked
#[test]
fn a_slide_with_no_velocity_is_not_blocked() {
    let source = "void() stone = { self.solid = 2; };\n";
    let buried = entity("stone", "0 0 -500", "");
    let slides = [
        (hexen2_run(source, &buried), FIRST),
        (run_on(&ledge(), source, &buried), 2),
    ];
    for (mut run, stone) in slides {
        let progs = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
        run.world.with_call(&progs, |call| {
            assert!(test_entity_position(call, stone).unwrap());
            assert_eq!(call.fly_move(stone, 0.1, &mut None).unwrap(), 0);
            call.server.rules = PhysicsRules::from(GameProfile::own(Game::QuakeWorld));
            assert_eq!(
                call.fly_move(stone, 0.1, &mut None).unwrap(),
                BLOCKED_FLOOR | BLOCKED_WALL
            );
        });
    }
}

// spec H2-12.10: a think that sets its next think inside the frame waits for the next frame
// spec PRULE-1.2: Hexen II's thinks once in a frame
#[test]
fn hexen2_thinks_once_a_frame() {
    let source = "void() thought = { self.health = self.health + 1; \
        self.nextthink = time + 0.01; };\n\
        void() thinker = { self.think = thought; self.nextthink = time + 0.01; };\n";
    let mut run = hexen2_run(source, &entity("thinker", "0 0 0", ""));
    run.frames(1, 0.1).unwrap();
    let thinks = run.world.float(FIRST, "health");
    run.frames(1, 0.1).unwrap();
    assert_eq!(run.world.float(FIRST, "health") - thinks, 1.0);
}

// spec DIFF-16.9: a Hexen II route's client sends its `_cl_playerclass` before it spawns
#[test]
fn a_hexen2_route_spawns_with_the_set_class() {
    let mut run = hexen2_run(
        "void() PutClientInServer = { self.health = self.playerclass; };\n",
        "",
    );
    let progs = qc_progs::Progs::read_with(&run.progs, qc_progs::ReadOptions::UNCHECKED).unwrap();
    assert!(run.world.cvar_set(&progs, "_cl_playerclass", "3").unwrap());
    let scenario = Scenario::parse("map m\nframes 5\nexpect field 1 health == 3\n").unwrap();
    let report = scenario.run(&mut run.world, &progs, &mut NoDriver);
    assert!(report.passed, "{report:?}");
}

// spec H2-4.3: Hexen II's remove refuses a client, which stays linked
#[test]
fn hexen2_a_refused_removal_leaves_the_client_linked() {
    let source = format!(
        "void(entity e) remove = #15;\n\
         void() PutClientInServer = {{ self.solid = 3; self.movetype = 3; {PLAYER_SIZE} \
         setorigin(self, '0 0 100'); remove(self); }};\n"
    );
    let mut run = hexen2_run(&source, "");
    run.connect();
    assert!(run.world.linked(P));
}

// spec H2-5.2: a SpawnTemp that takes over a temporary edict still in use frees it, which
// unlinks it
#[test]
fn hexen2_a_temporary_edict_taken_over_is_unlinked() {
    let source = "entity() SpawnTemp = #93;\n\
         void() temps = { local entity e; local float n; n = 0; \
         while (n < 30) { e = SpawnTemp(); e.solid = 1; setsize(e, '-8 -8 -8', '8 8 8'); \
         setorigin(e, '0 0 100'); n = n + 1; } };\n\
         void() later = { SpawnTemp(); };\n";
    let entities = [entity("temps", "0 0 0", ""), entity("later", "0 0 0", "")].concat();
    let run = hexen2_run(source, &entities);
    assert!(!run.world.linked(2));
    assert!(run.world.linked(3));
}

// spec H2-26.7: the startup text's stuffcmds runs the command line's `+_cl_playerclass 3`
// after a `default.cfg` set the class to 0, and uHexen2's has no usage check
#[test]
fn hexen2_stuffcmds_sets_the_class_from_the_command_line() {
    let options = LoadOptions {
        startup: b"_cl_playerclass 0\nstuffcmds\n".to_vec(),
        command_line: crate::CommandLine::new(
            ["-portals", "+_cl_playerclass", "3"]
                .map(str::to_owned)
                .to_vec(),
        ),
        ..LoadOptions::default()
    };
    let mut run = hexen2_with(&hexen2_ledge(), "", "", Vec::new(), options);
    assert_eq!(run.world.setting("_cl_playerclass"), Some(3.0));
    run.world.console("stuffcmds now\n");
    let progs = qc_progs::Progs::read_with(&run.progs, qc_progs::ReadOptions::UNCHECKED).unwrap();
    run.world.execute_console(&progs);
    assert!(run.world.take_console_output().is_empty());
}

// spec H2-29.1: each client sends its class as it signs on, so the server's slot and the
// edict PutClientInServer runs on hold it
// spec H2-29.2: the first local client's class is _cl_playerclass, and each local client or
// bot after it takes the class as many places after the first's, in turn, as its slot
// spec BOT-10.1: a bot sends its class between its name and its colours, as a client does
#[test]
fn hexen2_clients_and_bots_join_with_their_classes() {
    let source = "void() ClassChangeWeapon = {};\n\
        void() PutClientInServer = { self.health = 100; self.frags = self.playerclass; };\n";
    let options = LoadOptions {
        maxplayers: crate::MaxPlayers::new(5),
        settings: std::iter::once(("_cl_playerclass".to_owned(), "2".to_owned())).collect(),
        ..LoadOptions::default()
    };
    let mut run = hexen2_with(&hexen2_ledge(), source, "", Vec::new(), options);
    run.connect();
    run.connect();
    run.world.console("addbot\naddbot\n");
    let progs = qc_progs::Progs::read_with(&run.progs, qc_progs::ReadOptions::UNCHECKED).unwrap();
    run.world.execute_console(&progs);
    let classes: Vec<(f32, f32)> = (0..4)
        .map(|slot| {
            let id = crate::ClientId::new(slot).unwrap();
            let held = run.world.server.clients.get(id).unwrap();
            let held = held.hexen2().unwrap().playerclass;
            (held, run.world.float(id.edict(), "frags"))
        })
        .collect();
    // The Crusader, then the Necromancer, the Assassin and the Paladin in turn.
    assert_eq!(
        classes,
        [(2.0, 2.0), (3.0, 3.0), (4.0, 4.0), (1.0, 1.0)],
        "each slot's class and its edict's as it was put in"
    );
    assert_eq!(run.world.host_bots().len(), 2);
}

// spec H2-29.3: setclass on a client's edict sets its slot's class and sends it svc_stufftext
// "playerclass N"; on another edict it does neither
// spec H2-29.4: what PutClientInServer writes to the client is sent, the message cleared before
// the entrance script
#[test]
fn hexen2_setclass_tells_the_clients_slot() {
    let source = "void(entity e, float c) setclass = #66;\n\
        void() ClassChangeWeapon = {};\n\
        void() PutClientInServer = { self.health = 100; \
        if (!self.playerclass) setclass(self, 3); setclass(world, 2); };\n";
    let options = LoadOptions {
        settings: std::iter::once(("_cl_playerclass".to_owned(), "0".to_owned())).collect(),
        ..LoadOptions::default()
    };
    let mut run = hexen2_with(&hexen2_ledge(), source, "", Vec::new(), options);
    run.connect();
    let first = crate::ClientId::FIRST;
    let slot = run.world.server.clients.get(first).unwrap();
    assert_eq!(slot.hexen2().unwrap().playerclass, 3.0);
    assert_eq!(run.world.float(P, "playerclass"), 3.0);
    assert_eq!(
        run.world.float(0, "playerclass"),
        0.0,
        "the world is no client"
    );
    run.frames(1, 1.0 / 72.0).unwrap();
    let sent = run.world.take_messages(first).packets.concat();
    let stuffed = b"\x09playerclass 3\n\0";
    assert!(
        sent.windows(stuffed.len()).any(|bytes| bytes == stuffed),
        "svc_stufftext and the class: {:?}",
        String::from_utf8_lossy(&sent)
    );
}

// spec BOT-10.2: a bot reads a Hexen II player's class, manas, max_mana, max_health, flasks,
// flags2 and four armour pieces, of the client edicts alone
#[test]
fn a_bot_reads_a_hexen2_player() {
    let source = "void() PutClientInServer = { self.health = 100; self.playerclass = 3; \
        self.bluemana = 11; self.greenmana = 12; self.max_mana = 90; self.max_health = 70; \
        self.cnt_h_boost = 2; self.flags2 = 2048; self.armor_amulet = 20; \
        self.armor_helmet = 5; };\n";
    let mut run = hexen2_run(source, "");
    run.connect();
    let progs = qc_progs::Progs::read_with(&run.progs, qc_progs::ReadOptions::UNCHECKED).unwrap();
    let bodies = run.world.bodies(&progs);
    let player = bodies.iter().find(|body| body.number == P).unwrap();
    assert_eq!(
        player.game,
        crate::GameBody::Hexen2(Some(crate::Hexen2Body {
            playerclass: 3.0,
            bluemana: 11.0,
            greenmana: 12.0,
            max_mana: 90.0,
            max_health: 70.0,
            cnt_h_boost: 2.0,
            flags2: 2048.0,
            armour: [20.0, 0.0, 0.0, 5.0],
        }))
    );
    let world = bodies.iter().find(|body| body.number == 0).unwrap();
    assert_eq!(
        world.game,
        crate::GameBody::Hexen2(None),
        "the world is no client"
    );
}

// spec H2-4.15: dprintf and dprintv print to the developer console, the first parameter the
// format and the number or the vector its one argument
// spec BUILTIN-11.3: nothing is printed without `developer`
#[test]
fn hexen2_prints_numbers_for_a_developer() {
    let source = "void(string s, float f) dprintf = #60;\n\
        void(string s, vector v) dprintv = #64;\n\
        void() StartFrame = { dprintf(\"whole %s.\\n\", 3); dprintf(\"part %s\\n\", 2.5);\n\
          dprintv(\"%s\\n\", '1 2.5 -30'); dprintf(\"no number\\n\", 3); };\n";
    let mut run = hexen2_run(source, "");
    run.connect();
    drop(run.world.take_console_output());
    run.frames(1, 0.1).unwrap();
    assert!(run.world.take_console_output().is_empty());
    run.world.console("developer 1\n");
    let bytes = run.progs.clone();
    let progs = qc_progs::Progs::read_with(&bytes, qc_progs::ReadOptions::UNCHECKED).unwrap();
    run.world.execute_console(&progs);
    run.frames(1, 0.1).unwrap();
    assert_eq!(
        run.world.take_console_output(),
        [
            &b"whole 3."[..],
            b"part   2.5",
            b"'  1.0   2.5 -30.0'",
            b"no number"
        ]
    );
}
