// SPDX-License-Identifier: GPL-3.0-or-later

//! Moves that meet a model itself under FTEQW (FTEBI-46), where FTE's dedicated server cannot say
//! what is right, and the brushes that a map lists (FTEBI-47). What the two servers do alike is in
//! `docs/spec/vectors/fte-server/hits.qc`.

use qc_progs::{OpcodeSet, Progs, ReadOptions};
use qs_bsp::BspVersion;

use super::{P, PLAYER_SIZE, Running, compile_for_fteqw, ledge, moved, running_from, running_on};
use crate::fixtures::{bsp, listed_brushes};
use crate::{EngineProfile, LoadOptions, UserCmd};

const TIC: f64 = 0.05;

/// `shoot` prints a move in words that [`Shot::read`] understands. It is told from the entity
/// `stood`, and turned with it when `turned` is 1.
const BUILTINS: &str = "void(string s, ...) print = #339;\n\
    string(float n) ftos = #26;\n\
    string(string name) precache_model = #20;\n\
    string(vector v) vtos = #27;\n\
    void(vector angles) makevectors = #1;\n\
    void(string name, string value) cvar_set = #72;\n\
    void(entity e, string name) setmodel = #3;\n\
    void(vector a, vector b, float flags, entity e) traceline = #16;\n\
    void(vector a, vector l, vector h, vector b, float flags, entity e) tracebox = #0;\n\
    float(vector at) pointcontents = #41;\n\
    int trace_bone_id; int trace_triangle_id; int trace_brush_id;\n\
    entity stood; float turned;\n\
    vector(vector p) placed = { if (!turned) return p + stood.origin;\n\
    makevectors(stood.angles);\n\
    return stood.origin + v_forward * p_x - v_right * p_y + v_up * p_z; };\n\
    void(vector from, vector to) shoot = {\n\
    traceline(placed(from), placed(to), 4, world);\n\
    print(ftos(trace_fraction), \" \", ftos(trace_bone_id), \" \", ftos(trace_triangle_id), \" \",\n\
    ftos(trace_brush_id), \"\\n\"); };\n\
    void() around = {\n\
    shoot('60 1.5 3', '-60 1.7 3.2'); shoot('-60 1.5 3', '60 1.7 3.2');\n\
    shoot('1.5 60 3', '1.7 -60 3.2'); shoot('1.5 -60 3', '1.7 60 3.2');\n\
    shoot('1.5 1.2 60', '1.7 1.4 -60'); shoot('1.5 1.2 -60', '1.7 1.4 60'); };\n";

fn options() -> LoadOptions {
    LoadOptions {
        profile: EngineProfile::Fteqw,
        opcodes: OpcodeSet::Fteqw,
        ..LoadOptions::default()
    }
}

/// The models of the vectors.
fn files() -> Vec<(String, Vec<u8>)> {
    macro_rules! files {
        ($($name:literal),*) => {
            vec![$((
                concat!("models/", $name).to_owned(),
                include_bytes!(concat!("../../../../../docs/spec/vectors/fte-server/models/", $name))
                    .to_vec(),
            )),*]
        };
    }
    files![
        "bones.dpm",
        "bones.iqm",
        "bones.psa",
        "bones.psk",
        "bones.zym",
        "doom.md5anim",
        "doom.md5mesh",
        "life.mdl",
        "quake.mdl",
        "solid.obj"
    ]
}

/// What a move met.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shot {
    fraction: f32,
    /// The numbers of the bone, the triangle and the box, 0 for none.
    parts: [i32; 3],
}

impl Shot {
    fn read(line: &str) -> Self {
        let (fraction, parts) = line.split_once(' ').unwrap();
        let parts: Vec<i32> = parts.split(' ').map(|word| word.parse().unwrap()).collect();
        let fraction = fraction.parse().unwrap();
        let parts = parts.try_into().unwrap();
        Self { fraction, parts }
    }

    fn is_near(&self, other: &Self) -> bool {
        (self.fraction - other.fraction).abs() < 0.001 && self.parts == other.parts
    }
}

/// What a program prints that does `calls` to `stood`, which shows `model`, as the level starts.
fn printed(model: &str, calls: &str) -> String {
    let source = format!(
        "{BUILTINS}void() worldspawn = {{ precache_model(\"{model}\"); stood = spawn(); \
         stood.solid = 2; setmodel(stood, \"{model}\"); \
         setsize(stood, '-40 -40 -40', '40 40 40'); setorigin(stood, '0 0 200'); {calls} }};\n"
    );
    let mut run = running_from(&ledge(), compile_for_fteqw(&source), "", files(), options());
    String::from_utf8(std::mem::take(&mut run.world.server.console_out)).unwrap()
}

fn shots(model: &str, calls: &str) -> Vec<Shot> {
    let printed = printed(model, calls);
    let lines = printed.lines().filter(|line| line.starts_with(['0', '1']));
    let shots: Vec<_> = lines.map(Shot::read).collect();
    assert!(!shots.is_empty(), "{model}: {printed}");
    shots
}

fn assert_alike(name: &str, found: &[Shot], expected: &[Shot]) {
    assert_eq!(found.len(), expected.len(), "{name}");
    for (found, expected) in found.iter().zip(expected) {
        assert!(
            found.is_near(expected),
            "{name}: {found:?} is not {expected:?}"
        );
    }
}

// spec FTEBI-46.2, FTEBI-46.4: a model in a format whose corners FTE's dedicated server does not
// count is hit as the same one is in a format whose corners it does. The two pairs of formats have
// their triangles the other way round.
#[test]
fn every_format_with_bones_is_hit_alike() {
    for (name, known) in [
        ("models/bones.psk", "models/bones.iqm"),
        ("models/doom.md5mesh", "models/bones.iqm"),
        ("models/bones.dpm", "models/bones.zym"),
    ] {
        let known = shots(known, "around();");
        assert!(known.iter().any(|shot| shot.fraction < 1.0));
        assert_alike(name, &shots(name, "around();"), &known);
    }
}

// spec FTEBI-46.7, FTEBI-46.3: what is around a thing turns with it, so a move that turns too
// meets the same
#[test]
fn a_turned_model_is_hit_as_one_that_is_not() {
    for (name, turn) in [
        ("models/life.mdl", "'25 40 10'"),
        ("models/life.mdl", "'0 90 0'"),
        ("models/bones.iqm", "'0 40 0'"),
        ("models/solid.obj", "'0 -110 0'"),
    ] {
        let still = shots(name, "around();");
        assert!(still.iter().any(|shot| shot.fraction < 1.0), "{name}");
        let calls = format!("stood.angles = {turn}; turned = 1; around();");
        assert_alike(name, &shots(name, &calls), &still);
    }
}

// spec FTEBI-46.3: `r_meshpitch` says which way a pitch turns a model
#[test]
fn a_models_pitch_is_the_other_way() {
    let still = shots("models/bones.iqm", "around();");
    let calls = "stood.angles = '-25 0 0'; turned = 1; around();";
    let as_told = shots("models/bones.iqm", calls);
    assert!(
        !still.iter().zip(&as_told).all(|(a, b)| a.is_near(b)),
        "a pitch is not turned by as it is"
    );
    let calls = "cvar_set(\"r_meshpitch\", \"1\"); stood.angles = '-25 0 0'; turned = 1; around();";
    assert_alike("as it is", &shots("models/bones.iqm", calls), &still);
}

/// How far a player gets that a command moves along x at `model`, which stands as `stood` in its way.
fn walked(model: &str, stood: &str) -> f32 {
    let source = format!(
        "{BUILTINS}void() worldspawn = {{ precache_model(\"{model}\"); stood = spawn(); \
         setmodel(stood, \"{model}\"); setsize(stood, '-16 -16 -16', '16 16 16'); \
         stood.solid = 4; stood.movetype = 7; setorigin(stood, '0 0 20'); {stood} }};\n\
         void() PutClientInServer = {{ self.health = 100; self.solid = 3; self.movetype = 3; \
         {PLAYER_SIZE} setorigin(self, '-60 2 24.1'); }};\n"
    );
    let options = LoadOptions {
        settings: vec![("sv_nqplayerphysics".to_owned(), "0".to_owned())],
        ..options()
    };
    let mut run: Running = running_from(&ledge(), compile_for_fteqw(&source), "", files(), options);
    run.connect();
    let ahead = UserCmd {
        forward: 320.0,
        ..UserCmd::default()
    };
    moved(&mut run, ahead, 12, TIC).vector(P, "origin")[0]
}

// spec FTEBI-46.6: a player is stopped by the triangles of a model that stands as a part of the
// map does, but never by a Half-Life model
#[test]
fn a_player_meets_the_triangles() {
    let free = walked("models/solid.obj", "stood.solid = 0;");
    assert!(free > 20.0, "nothing is in the way: {free}");
    for name in ["models/solid.obj", "models/bones.iqm", "models/quake.mdl"] {
        let end = walked(name, "");
        assert!(end < free - 8.0, "{name} stops a player, who is at {end}");
        // The entity's box would stop the player's at -32.
        assert!(end > -31.0, "{name} is met by its box: {end}");
    }
    assert!((walked("models/life.mdl", "") - free).abs() < 0.1);
}

/// A map whose pit has a list of brushes: one box from 40 to 56, each way along x and y, and as
/// high.
fn on_listed(source: &str) -> Running {
    let mut lump: Vec<u8> = [1_u32, 0, 1, 0]
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .collect();
    let corners = [40.0_f32, 40.0, 40.0, 56.0, 56.0, 56.0];
    lump.extend(corners.iter().flat_map(|part| part.to_le_bytes()));
    lump.extend((-2_i16).to_le_bytes());
    lump.extend(0_u16.to_le_bytes());
    let mut map = bsp(&ledge());
    map.bytes = Box::leak(listed_brushes(lump).into_boxed_slice());
    map.entity_lump = b"{\n\"classname\" \"worldspawn\"\n}\n";
    running_on(&map, compile_for_fteqw(source), files(), options())
}

// spec FTEBI-47.2: a list of brushes stands for the hulls of a map
#[test]
fn a_maps_brushes_stand_for_its_hulls() {
    let source = format!(
        "{BUILTINS}void() worldspawn = {{\n\
         print(ftos(pointcontents('48 48 48')), \" \", ftos(pointcontents('48 48 -8')), \"\\n\");\n\
         traceline('48 48 90', '48 48 -90', 0, world); print(vtos(trace_endpos), \"\\n\");\n\
         tracebox('48 80 48', '-5 -5 -5', '5 5 5', '48 0 48', 0, world);\n\
         print(vtos(trace_endpos), \"\\n\"); }};\n"
    );
    let run = on_listed(&source);
    let said = String::from_utf8_lossy(&run.world.server.console_out).into_owned();
    let lines: Vec<_> = said.lines().collect();
    assert_eq!(
        lines,
        [
            "-2 -1",
            "'48.000000 48.000000 56.031250'",
            "'48.000000 61.031250 48.000000'"
        ],
        "the brush is there and the floor is not"
    );
}

// spec FTEBI-48.2, FTEBI-48.3: a program is told of a level that is Half-Life's
#[test]
fn a_program_knows_a_half_life_map() {
    let source = "void(string s, ...) print = #339;\n\
        string(float n) ftos = #26;\n\
        float(string name) cvar = #45;\n\
        string(entity e, string key) infokey = #80;\n\
        void() tell = { print(ftos(cvar(\"halflifebsp\")), \"<\", infokey(world, \"*bspversion\"),\n\
        \"><\", infokey(world, \"*startspot\")); print(\"><\", infokey(world, \"*cheats\"), \"><\",\n\
        infokey(world, \"map\"), \">\"); };\n\
        void() worldspawn = { tell(); };\n\
        void() StartFrame = { if (time > 1.21) tell(); };\n";
    let said = |version, settings: &[(&str, &str)]| {
        let mut map = bsp(&ledge());
        map.version = version;
        map.entity_lump = b"{\n\"classname\" \"worldspawn\"\n}\n";
        let owned = |(name, value): &(&str, &str)| ((*name).to_owned(), (*value).to_owned());
        let options = LoadOptions {
            startspot: Some("c1a0".to_owned()),
            settings: settings.iter().map(owned).collect(),
            ..options()
        };
        let mut run = running_on(&map, compile_for_fteqw(source), files(), options);
        let progs = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
        run.world.settle(&progs).unwrap();
        run.frames(2, TIC).unwrap();
        String::from_utf8_lossy(&run.world.server.console_out).into_owned()
    };
    let half_life = said(BspVersion::Valve, &[("sv_cheats", "1")]);
    assert_eq!(half_life, "1<30><c1a0><ON><>1<30><c1a0><ON><test>");
    let quake = said(BspVersion::Bsp29, &[]);
    assert_eq!(quake, "0<><c1a0><><>0<><c1a0><><test>");
}
