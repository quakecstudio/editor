// SPDX-License-Identifier: GPL-3.0-or-later

//! A level that FTE runs: a player on one of Half-Life's maps, what the server says of the level,
//! and the globals that tell a program of a trace.

use qc_builtins::info::InfoTable;
use qc_progs::{Engine, Progs};
use qs_bsp::{BSP_HEADNODE_SLOTS, BspVersion, ClipNode};

use super::host::on_fteqw;
use super::{
    PLAYER_SIZE, Running, bsp_file, compile_for_fteqw, entity, quake_on, running_from, running_on,
};
use crate::collision::surfaces::tests::{Floor, Painted};
use crate::fixtures::{CONTENTS_EMPTY, CONTENTS_SOLID, MapSpec, node, plane};
use crate::{ClientId, LoadOptions, UserCmd};

/// The planes of [`corridor`] for a hull: how far its box goes to the side, down and up.
struct Reach {
    side: f32,
    down: f32,
    up: f32,
}

/// The heights of the floor, of the step from x 100 on, and of the ceiling from x 200 on.
const FLOOR: f32 = 0.0;
const STEP: f32 = 16.0;
const CEILING: f32 = 56.0;

/// One of Half-Life's maps: a floor, a step up, and then a passage 40 high that a player has to
/// duck in.
fn corridor() -> MapSpec {
    let hulls = [
        Reach {
            side: 0.0,
            down: 0.0,
            up: 0.0,
        },
        Reach {
            side: 16.0,
            down: 36.0,
            up: 36.0,
        },
        Reach {
            side: 32.0,
            down: 32.0,
            up: 32.0,
        },
        Reach {
            side: 16.0,
            down: 18.0,
            up: 18.0,
        },
    ];
    let mut spec = MapSpec {
        planes: Vec::new(),
        nodes: Vec::new(),
        clipnodes: Vec::new(),
        version: BspVersion::Valve,
        heads: [0; BSP_HEADNODE_SLOTS],
        ..MapSpec::default()
    };
    for (number, hull) in hulls.iter().enumerate() {
        let first = spec.planes.len();
        let along = |x: f32| plane([1.0, 0.0, 0.0], x - hull.side, 0);
        let up = |z: f32| plane([0.0, 0.0, 1.0], z, 2);
        spec.planes.extend([
            along(200.0),
            up(STEP + hull.down),
            up(CEILING - hull.up),
            along(100.0),
            up(STEP + hull.down),
            up(FLOOR + hull.down),
        ]);
        // The passage, its floor and its ceiling; the step, its top and the floor.
        let (open, solid) = (None, Some(()));
        let children = [
            [Ok(1), Ok(3)],
            [Ok(2), Err(solid)],
            [Err(solid), Err(open)],
            [Ok(4), Ok(5)],
            [Err(open), Err(solid)],
            [Err(open), Err(solid)],
        ];
        if number == 0 {
            let leaf = |end: Option<()>| if end.is_some() { -1 } else { -2 };
            let nodes = children.iter().enumerate();
            spec.nodes = nodes
                .map(|(n, sides)| node(n, sides.map(|side| side.unwrap_or_else(leaf))))
                .collect();
        } else {
            let base = i32::try_from(spec.clipnodes.len()).unwrap();
            spec.heads[number] = base;
            let end = |end: Option<()>| {
                if end.is_some() {
                    CONTENTS_SOLID
                } else {
                    CONTENTS_EMPTY
                }
            };
            let nodes = children.iter().enumerate();
            spec.clipnodes.extend(nodes.map(|(n, sides)| ClipNode {
                planenum: i32::try_from(first + n).unwrap(),
                children: sides.map(|side| side.map_or_else(end, |node: i32| base + node)),
            }));
        }
    }
    spec
}

/// What puts the player at the start of the corridor, as large as `health` of the world says.
const PLAYER: &str = "void() PutClientInServer = { self.solid = 3; self.movetype = 3; \
    self.health = 100; setorigin(self, '0 0 40'); setsize(self, '-16 -16 -36', '16 16 36'); };\n\
    void() PlayerPreThink = { if (self.impulse == 1) { \
    setsize(self, '-16 -16 -18', '16 16 18'); self.impulse = 0; } };\n";

// spec FTEBI-48.1: a player walks on one of Half-Life's maps, up a step, and ducks to go on
#[test]
fn a_player_walks_through_half_lifes_map() {
    let options = LoadOptions {
        profile: quake_on(Engine::Fteqw),
        ..LoadOptions::default()
    };
    let program = compile_for_fteqw(PLAYER);
    let mut run = running_from(&corridor(), program, "", Vec::new(), options);
    run.connect();
    let forward = UserCmd {
        forward: 200.0,
        ..UserCmd::default()
    };
    let walk = |run: &mut Running, command: UserCmd| {
        let mut lowest = f32::MAX;
        for _ in 0..60 {
            run.world.set_command(ClientId::FIRST, command);
            run.frames(1, 0.05).unwrap();
            let [_, _, z] = run.world.vector(1, "origin");
            lowest = lowest.min(z + run.world.vector(1, "mins")[2]);
        }
        (run.world.vector(1, "origin"), lowest)
    };
    let ([x, _, z], lowest) = walk(&mut run, forward);
    assert!((x - 184.0).abs() < 0.1, "the passage is too low: {x}");
    assert!((z - 36.0 - STEP).abs() < 0.1, "on the step: {z}");
    assert!(lowest >= FLOOR, "the floor holds the player: {lowest}");
    let ducked = UserCmd {
        impulse: 1,
        ..forward
    };
    let ([x, _, z], lowest) = walk(&mut run, ducked);
    assert!(x > 300.0, "a player who ducks goes through: {x}");
    assert!(
        (z - 18.0 - STEP).abs() < 0.1,
        "on the floor of the passage: {z}"
    );
    assert!(lowest >= STEP, "{lowest}");
}

// spec FTEBI-21.14: a player is as deep in a brush model that is a liquid as in the map's own,
// and a ladder is no liquid
#[test]
fn a_player_swims_in_a_brush_model() {
    // A tank 200 deep whose surface is at its origin.
    let tank = MapSpec {
        planes: vec![plane([0.0, 0.0, 1.0], 0.0, 2)],
        nodes: vec![node(0, [-2, -1])],
        clipnodes: vec![ClipNode {
            planenum: 0,
            children: [CONTENTS_EMPTY, CONTENTS_SOLID],
        }],
        ..MapSpec::default()
    };
    let tank = bsp_file(&tank, [-64.0, -64.0, -200.0], [64.0, 64.0, 0.0]);
    let water = |surface: f32, skin: i32| {
        let program = compile_for_fteqw(&format!(
            "void() worldspawn = {{ precache_model(\"maps/b_tank.bsp\"); }};\n\
             void() tank = {{ self.solid = 4; self.movetype = 7; self.skin = {skin}; \
             setmodel(self, \"maps/b_tank.bsp\"); setorigin(self, self.origin); }};\n\
             void() PutClientInServer = {{ self.health = 100; self.solid = 3; self.movetype = 3; \
             self.view_ofs = '0 0 22'; {PLAYER_SIZE} setorigin(self, '0 0 100'); }};\n"
        ));
        let options = LoadOptions {
            profile: quake_on(Engine::Fteqw),
            ..LoadOptions::default()
        };
        let files = vec![("maps/b_tank.bsp".to_owned(), tank.clone())];
        let entities = entity("tank", &format!("0 0 {surface}"), "");
        let mut run = running_from(&MapSpec::default(), program, &entities, files, options);
        run.connect();
        run.world.set_command(ClientId::FIRST, UserCmd::default());
        run.frames(1, 0.01).unwrap();
        ["waterlevel", "watertype"].map(|field| run.world.float(1, field))
    };
    // The feet are at 76, the waist at 104 and the eyes at 122.
    for (surface, level) in [(70.0, 0.0), (90.0, 1.0), (113.0, 2.0), (140.0, 3.0)] {
        let kind = if level > 0.0 { -3.0 } else { -1.0 };
        assert_eq!(water(surface, -3), [level, kind], "{surface}");
    }
    assert_eq!(water(140.0, -4), [3.0, -4.0]);
    assert_eq!(water(140.0, -5), [3.0, -5.0]);
    assert_eq!(water(140.0, -6), [3.0, -6.0]);
    assert_eq!(water(140.0, -16), [0.0, -1.0]);
}

/// A level of `version` that FTE runs, whose `ticker` runs `calls`.
fn level_of(version: BspVersion, calls: &str, startup: &[u8]) -> Running {
    let source = format!(
        "float(string name) checkcommand = #0;\nvoid(string s, ...) print = #0;\n\
         string(float n) ftos = #0;\nfloat(string s) cvar = #0;\n\
         void() ticker = {{ {calls} }};\n"
    );
    let options = LoadOptions {
        profile: quake_on(Engine::Fteqw),
        startup: startup.to_vec(),
        ..LoadOptions::default()
    };
    let spec = MapSpec {
        version,
        ..MapSpec::default()
    };
    let program = compile_for_fteqw(&source);
    let mut run = running_from(
        &spec,
        program,
        &entity("ticker", "0 0 0", ""),
        Vec::new(),
        options,
    );
    let progs = run.progs.clone();
    run.world.settle(&Progs::read(&progs).unwrap()).unwrap();
    run
}

fn console(run: &Running) -> String {
    String::from_utf8_lossy(&run.world.server.console_out).into_owned()
}

/// What the server's info has under `key`.
fn told(run: &mut Running, key: &str) -> String {
    let engine = run.world.server.builtins.engine_mut();
    let info = engine.cvars.info_mut();
    let value = info.value_for_key(InfoTable::Server, key.as_bytes());
    String::from_utf8_lossy(value.text()).into_owned()
}

// spec FTEBI-48.2: a program asks whether the map is Half-Life's
// spec FTEBI-48.3: the server's info tells whose map it is, its name, and of cheats
#[test]
fn the_server_tells_of_the_level() {
    for (version, startup, expected) in [
        (
            BspVersion::Valve,
            &b"sv_cheats 1\n"[..],
            ["1", "30", "ON", "test", ""],
        ),
        (
            BspVersion::Bsp29,
            b"sv_cheats 0\n",
            ["0", "", "", "test", ""],
        ),
    ] {
        let mut run = level_of(version, "print(ftos(cvar(\"halflifebsp\")));", startup);
        let keys = ["*bspversion", "*cheats", "map", "*startspot"];
        let [version, cheats, map, place] = keys.map(|key| told(&mut run, key));
        let asked = console(&run);
        assert_eq!([asked, version, cheats, map, place], expected);
    }
}

// spec FTEBI-20.9: a program reads the name of a face's texture, and of a texture of the file
#[test]
fn a_program_reads_the_names_of_textures() {
    let painted = |name| {
        Some(Painted {
            name,
            ..Painted::default()
        })
    };
    let textures = [painted(b"stone"), painted(b"metal")];
    let floor = Floor {
        textures: &textures,
        ..Floor::default()
    };
    let program = compile_for_fteqw(
        "string(entity e, float face) getsurfacetexture = #0;\nvoid(string s, ...) print = #0;\n\
         void() ticker = { local float i; \
         for (i = 1; i > -4; i--) print(\"[\", getsurfacetexture(world, i), \"]\"); };\n",
    );
    let options = LoadOptions {
        profile: quake_on(Engine::Fteqw),
        ..LoadOptions::default()
    };
    let ticker = entity("ticker", "0 0 0", "");
    let run = running_on(floor.bsp(), program, &ticker, Vec::new(), options);
    assert_eq!(console(&run), "[][stone][stone][metal][]");
}

// spec FTEBI-20.7: an alias is a name that the console has
#[test]
fn an_alias_is_a_command_of_its_own_kind() {
    let calls = "print(ftos(checkcommand(\"mine\")), ftos(checkcommand(\"Mine\")));";
    let run = level_of(BspVersion::Bsp29, calls, b"alias mine echo\n");
    assert_eq!(console(&run), "20");
}

/// What `says` prints after a line down to the floor in a program that declares `globals`.
fn traced(globals: &str, says: &str, startup: &str) -> String {
    let source = format!(
        "{globals}void(string s, ...) print = #0;\nstring(float n) ftos = #0;\n\
         void(vector a, vector b, float kind, entity e) line = #16;\n\
         void() ticker = {{ line('0 0 50', '0 0 -50', 0, world); {says} }};\n"
    );
    let options = LoadOptions {
        startup: startup.as_bytes().to_vec(),
        ..LoadOptions::default()
    };
    console(&on_fteqw(&source, "", options))
}

// spec FTEBI-22.2: the contents are in the global that the program has, by its type
#[test]
fn the_contents_are_in_the_global_that_a_program_has() {
    let as_float = "print(ftos(trace_endcontents));";
    assert_eq!(traced("float trace_endcontents;\n", as_float, ""), "1");
    let as_int = "print(ftos((float)trace_endcontents));";
    assert_eq!(traced("int trace_endcontents;\n", as_int, ""), "1");
    // One with a letter after it is set in place of the bare one.
    let both = "float trace_endcontents, trace_endcontentsf;\n";
    let says = "print(ftos(trace_endcontents), ftos(trace_endcontentsf));";
    assert_eq!(traced(both, says, ""), "01");
}

// spec FTEBI-21.15: a program has none of the fields and globals that it does not declare
#[test]
fn a_program_lacks_what_it_does_not_declare() {
    let boxed = "self.solid = 2; setsize(self, '-8 -8 -8', '8 8 8'); setorigin(self, '0 0 50'); \
                 line('100 0 50', '-100 0 50', 0, self.owner); \
                 print(trace_ent == self ? \"met\" : \"passed\");";
    assert_eq!(traced("", boxed, ""), "met");
    // The same box in no dimension at all.
    let hidden = format!("self.dimension_solid = 0; {boxed}");
    let fields = ".float dimension_solid, dimension_hit;\n";
    assert_eq!(traced(fields, boxed, ""), "met");
    assert_eq!(
        traced(fields, &hidden, ""),
        "met",
        "the world meets everything"
    );
    let own = format!("self.owner = spawn(); {hidden}");
    assert_eq!(traced(fields, &own, ""), "passed");
}

// spec FTEBI-21.6: a setting says whether what is not solid is linked, and so is met once it is solid
#[test]
fn a_setting_links_what_is_not_solid() {
    let says = "setsize(self, '-8 -8 -8', '8 8 8'); self.solid = 0; setorigin(self, '0 0 50'); \
                self.solid = 2; line('100 0 50', '-100 0 50', 0, world); \
                print(trace_ent == self ? \"met\" : \"passed\");";
    let met = |setting: &str| {
        traced(
            "",
            says,
            &format!("sv_gameplayfix_nolinknonsolid {setting}\n"),
        )
    };
    assert_eq!([met("1"), met("0")], ["met", "passed"]);
}

// spec FTEBI-22.2: how far a move got that began in a solid
#[test]
fn a_setting_says_how_far_a_stuck_move_gets() {
    let says = "self.solid = 2; setsize(self, '-8 -8 -8', '8 8 8'); setorigin(self, '0 0 50'); \
                line('0 0 50', '0 0 -50', 0, world); \
                print(ftos(trace_startsolid), trace_fraction == 1 ? \" whole\" : \" part\");";
    let fraction = |honest: &str| {
        traced(
            "",
            says,
            &format!("sv_gameplayfix_honest_tracelines {honest}\n"),
        )
    };
    assert_eq!(fraction("0"), "1 whole");
    assert_eq!(fraction("1"), "1 part");
}
