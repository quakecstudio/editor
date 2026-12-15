// SPDX-License-Identifier: GPL-3.0-or-later

//! An agent finishes a level by discovery (L-203, AGT-11): a script, not a model, plays a
//! generated level in Quake, QuakeWorld and Hexen II through the workbench's `game.state`,
//! `game.go_to` and `game.act`, as MCP calls them, on a game embedded in the test's process.
//! It never reads the map: it goes where `game.state`'s view and the entities the player's
//! client was sent show it, takes the keys it sees, opens the doors it finds, shoots the
//! monsters that find it, and ends when it walks into the exit.
//!
//! No Quake or Hexen II code reaches `cargo xtask ci`, so the level plays on QuakeC the test
//! compiles, which defines only the classes the level is made with.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::PathBuf;

use qc_edict::system::SystemDefs;
use qc_progs::{Definitions, Game as GameKind};
use qc_types::Etype;
use qs_bsp::BspFormat;
use qs_map_gen::{Classes, Request, Roster, Size};
use qs_play_test::{Explorer, Play, Rules};
use qs_vfs::testing::hexen2_registered_paks;
use qs_wad::write::WadBuilder;
use qs_workbench::{CONSOLE, PLAY, PreviewConfig};
use serde_json::json;

use crate::water_escape::JUMPS;

/// The level's name: its exit loads it again.
const LEVEL: &str = "gen";
/// The generated level each game plays.
const SEED: u64 = 4;
/// The most commands the script runs before it gives up.
const MOST_MOVES: usize = 400;

/// The textures of id's levels a generated level may be painted with.
const TEXTURES: &[&str] = &[
    "tech04_1",
    "sfloor4_1",
    "tech01_1",
    "tech03_1",
    "adoor01_2",
    "wbrick1_5",
    "city4_7",
    "wizwood1_8",
    "wizmet1_2",
    "door02_2",
    "metal4_4",
    "metal5_2",
    "metal2_2",
    "rune1_1",
    "door01_2",
    "*lava1",
    "*slime0",
    "*water1",
    "*teleport",
    "sky1",
    "sky4",
    "trigger",
];

/// The games played, each with its definitions, the folder of its install the game data is
/// in, its monster and what its project's `quakec.toml` says of it.
#[derive(Clone, Copy, Debug)]
struct Played {
    game: GameKind,
    definitions: Definitions,
    base: &'static str,
    roster: Roster,
    monster: &'static str,
    project: &'static str,
    progs: &'static str,
    jumps: Jumps,
}

/// Where the player's jump and climb out of water are made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Jumps {
    /// In the progs, as id's `client.qc` makes them ([`JUMPS`]).
    Progs,
    /// In the engine's player move, as QuakeWorld's (QW-11).
    Engine,
}

const GAMES: [Played; 3] = [
    Played {
        game: GameKind::Quake,
        definitions: Definitions::Quake,
        base: "id1",
        roster: Roster::Quake,
        monster: "monster_army",
        project: "game = \"quake\"\n",
        progs: "progs.dat",
        jumps: Jumps::Progs,
    },
    Played {
        game: GameKind::QuakeWorld,
        definitions: Definitions::QuakeWorld,
        base: "id1",
        roster: Roster::Quake,
        monster: "monster_army",
        project: "game = \"quakeworld\"\n",
        progs: "qwprogs.dat",
        jumps: Jumps::Engine,
    },
    Played {
        game: GameKind::Hexen2,
        definitions: Definitions::Hexen2V111,
        base: "data1",
        roster: Roster::Hexen2,
        monster: "monster_imp_fire",
        project: "dialect = \"fteqcc\"\ngame = \"hexen2\"\n",
        progs: "progs.dat",
        jumps: Jumps::Progs,
    },
];

/// The builtins the game calls (`pr_cmds.c`), but `changelevel`, which Hexen II's takes two
/// strings for.
const BUILTINS: &str = "\
void(vector ang) makevectors = #1;
void(entity e, vector o) setorigin = #2;
void(entity e, string m) setmodel = #3;
void(entity e, vector min, vector max) setsize = #4;
vector(vector v) normalize = #9;
float(vector v) vlen = #12;
void(entity e) remove = #15;
void(vector v1, vector v2, float nomonsters, entity forent) traceline = #16;
entity(entity start, .string fld, string match) find = #18;
string(string s) precache_model = #20;
";
/// The exit's `map` field, `changelevel` and the exit's call of it: Quake's takes the level, Hexen II's the level and
/// the place in it to start at (H2-4.13), none here.
const QUAKE_EXIT: &str = "\
.string map;
void(string s) changelevel = #70;
void() leave = { changelevel(self.map); };
";
const HEXEN2_EXIT: &str = "\
.string map;
void(string s1, string s2) changelevel = #70;
void() leave = { changelevel(self.map, \"\"); };
";

/// The game: the player, who shoots what it looks at; the key, which it takes; doors, which
/// open when a player who has the key their lock needs touches them; health; a monster that
/// hurts a player it sees within 512 units every half second; and the exit. `MONSTER` is the
/// monster's class.
const GAME_QC: &str = "\
.float has_key, next_shot;
entity the_player;
void() key_touch;
void() health_touch;
void() door_touch;
void() exit_touch;
void() worldspawn = { precache_model(\"progs/player.mdl\"); };
void() info_player_start = {};
void() PutClientInServer = {
    local entity spot;
    spot = find(world, classname, \"info_player_start\");
    the_player = self;
    self.classname = \"player\";
    self.health = 100;
    self.takedamage = 1;
    self.solid = 3;
    self.movetype = 3;
    self.flags = 8;
    self.view_ofs = '0 0 22';
    setsize(self, '-16 -16 -24', '16 16 32');
    setorigin(self, spot.origin);
};
void() shoot = {
    local vector start;
    if (!self.button0 || time < self.next_shot)
        return;
    self.next_shot = time + 0.3;
    makevectors(self.v_angle);
    start = self.origin + self.view_ofs;
    traceline(start, start + v_forward * 2048, 0, self);
    if (trace_ent.takedamage && trace_ent != world) {
        trace_ent.health = trace_ent.health - 25;
        if (trace_ent.health <= 0)
            remove(trace_ent);
    }
};
void() item_key1 = {
    self.solid = 1;
    setmodel(self, \"progs/player.mdl\");
    setsize(self, '-16 -16 -24', '16 16 32');
    setorigin(self, self.origin);
    self.touch = key_touch;
};
void() key_touch = {
    if (other.classname != \"player\")
        return;
    other.has_key = 1;
    remove(self);
};
void() item_health = {
    self.solid = 1;
    setmodel(self, \"progs/player.mdl\");
    setsize(self, '-16 -16 -24', '16 16 32');
    setorigin(self, self.origin);
    self.touch = health_touch;
};
void() health_touch = {
    if (other.classname != \"player\")
        return;
    other.health = other.health + 25;
    remove(self);
};
void() door_touch = {
    if (other.classname != \"player\")
        return;
    if ((self.spawnflags & 24) && !other.has_key)
        return;
    remove(self);
};
void() func_door = {
    self.solid = 4;
    self.movetype = 7;
    setmodel(self, self.model);
    self.touch = door_touch;
};
void() exit_touch = {
    if (other.classname != \"player\")
        return;
    leave();
};
void() trigger_changelevel = {
    self.solid = 1;
    setmodel(self, self.model);
    self.modelindex = 0;
    self.touch = exit_touch;
};
void() monster_think = {
    self.nextthink = time + 0.5;
    if (the_player.health <= 0)
        return;
    traceline(self.origin, the_player.origin, 1, self);
    if (trace_fraction < 1 || vlen(the_player.origin - self.origin) > 512)
        return;
    the_player.dmg_take = 2;
    the_player.dmg_inflictor = self;
    the_player.health = the_player.health - 2;
};
void() MONSTER = {
    self.solid = 3;
    self.movetype = 4;
    self.takedamage = 1;
    self.health = 50;
    self.flags = 32;
    setmodel(self, \"progs/player.mdl\");
    setsize(self, '-16 -16 -24', '16 16 40');
    setorigin(self, self.origin);
    self.think = monster_think;
    self.nextthink = time + 1;
};
";

/// The player's thinking before each move: it shoots, and in a game whose progs does, jumps
/// and climbs out of water.
const PRE_THINK: &str = "\
void() PlayerPreThink = {
    if (self.waterlevel == 2)
        CheckWaterJump();
    if (self.button2)
        PlayerJump();
    else
        self.flags = self.flags | FL_JUMPRELEASED;
    shoot();
};
";
const PRE_THINK_SHOOTS: &str = "void() PlayerPreThink = { shoot(); };\n";

impl Played {
    /// The classes the game's QuakeC defines, which the level is made with.
    fn classes(self) -> Classes {
        let mut names: BTreeSet<String> = [
            "info_player_start",
            "item_health",
            "func_door",
            "trigger_changelevel",
            self.monster,
        ]
        .map(str::to_owned)
        .into();
        if self.roster == Roster::Quake {
            names.insert("item_key1".to_owned());
        }
        Classes::Named(names)
    }

    /// The project's QuakeC files: the system definitions, the builtins, the jumps when the
    /// progs makes them, the game, and an empty function for every entry point it does not
    /// define.
    fn sources(self) -> Vec<(&'static str, String)> {
        let defs = SystemDefs::of(self.definitions);
        let target = match self.game {
            GameKind::Hexen2 => "#pragma target hexen2\n",
            GameKind::Quake | GameKind::QuakeWorld => "",
        };
        let exit = match self.game {
            GameKind::Hexen2 => HEXEN2_EXIT,
            GameKind::Quake | GameKind::QuakeWorld => QUAKE_EXIT,
        };
        let mut files = vec![
            ("defs.qc", format!("{target}{}", defs.defs_source())),
            ("builtins.qc", format!("{BUILTINS}{exit}")),
        ];
        let mut game = GAME_QC.replace("MONSTER", self.monster);
        match self.jumps {
            Jumps::Progs => {
                files.push(("jumps.qc", JUMPS.to_owned()));
                game.push_str(PRE_THINK);
            }
            Jumps::Engine => game.push_str(PRE_THINK_SHOOTS),
        }
        let mut stubs = String::new();
        for var in defs.globals() {
            if var.etype == Etype::Function && !game.contains(&format!("void() {} =", var.name)) {
                writeln!(stubs, "void() {} = {{}};", var.name).unwrap();
            }
        }
        files.push(("game.qc", game));
        files.push(("stubs.qc", stubs));
        files
    }
}

/// A folder of the test's, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        // The search path finds its folders by name from the root, so not through macOS's
        // `/var` link; Windows' verbatim prefix is taken off, as the host joins with `/`.
        let canonical = std::env::temp_dir().canonicalize().unwrap();
        let plain = canonical.to_str().unwrap();
        let root = PathBuf::from(plain.strip_prefix(r"\\?\").unwrap_or(plain))
            .join(format!("qs-agent-play-{name}-{}", std::process::id()));
        let _gone = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn write(&self, path: &str, bytes: &[u8]) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _gone = std::fs::remove_dir_all(&self.0);
    }
}

/// A model of one triangle, for every model the game looks for.
fn model() -> Vec<u8> {
    use qs_mdl::mdl::make::{Pose, PoseEntry, Shape};
    use qs_mdl::mdl::write::ModelSkin;
    use qs_mdl::mdl::{StVert, Triangle};
    let corner = |s, t| StVert { onseam: 0, s, t };
    Shape {
        skin_width: 4,
        skin_height: 4,
        skins: vec![ModelSkin::Single(vec![0; 16])],
        stverts: vec![corner(0, 0), corner(3, 0), corner(0, 3)],
        triangles: vec![Triangle::id(1, [0, 1, 2])],
        poses: vec![PoseEntry::Single(Pose {
            name: b"stand".to_vec(),
            positions: vec![[0.0, 0.0, 0.0], [16.0, 0.0, 0.0], [0.0, 0.0, 32.0]],
        })],
        eye_position: [0.0, 0.0, 22.0],
        flags: 0,
        synctype: 0,
    }
    .build()
    .unwrap()
    .to_bytes()
    .unwrap()
}

/// SPR-1: a sprite of one frame of one pixel.
fn sprite() -> Vec<u8> {
    let int = |v: i32| v.to_le_bytes();
    let float = |v: f32| v.to_le_bytes();
    [
        b"IDSP".as_slice(),
        &int(1),
        &int(0),
        &float(1.0),
        &int(1),
        &int(1),
        &int(1),
        &float(0.0),
        &int(0),
        &int(0),
        &int(0),
        &int(0),
        &int(1),
        &int(1),
        &[0],
    ]
    .concat()
}

/// A game install of `played`: the palette, the models and pictures the server and the client
/// look for, and what makes the folder an install.
fn install(scratch: &Scratch, played: Played) {
    let base = played.base;
    scratch.write(&format!("{base}/gfx/palette.lmp"), &[0; 768]);
    // FS-4.2: a registered game, which reads loose files in folders.
    let pop: Vec<u8> = qs_vfs::FS_POP_TABLE
        .iter()
        .flat_map(|v| v.to_be_bytes())
        .collect();
    scratch.write(&format!("id1/{}", qs_vfs::FS_POP_PATH), &pop);
    for name in ["progs/player.mdl", "progs/eyes.mdl"]
        .iter()
        .chain(&qs_client::CLIENT_BEAM_MODELS)
    {
        scratch.write(&format!("{base}/{name}"), &model());
    }
    scratch.write(&format!("{base}/progs/s_explod.spr"), &sprite());
    // WAD2-1: a WAD of no lumps.
    scratch.write(
        &format!("{base}/gfx.wad"),
        &[
            b"WAD2".as_slice(),
            &0_i32.to_le_bytes(),
            &12_i32.to_le_bytes(),
        ]
        .concat(),
    );
    match played.game {
        GameKind::Hexen2 => {
            scratch.write("data1/strings.txt", b"\n");
            // H2-27: the console's characters, 256 by 128 pixels with no header.
            scratch.write("data1/gfx/menu/conchars.lmp", &vec![0; 256 * 128]);
            let pixel = [&1_i32.to_le_bytes()[..], &1_i32.to_le_bytes(), &[0]].concat();
            for name in ["conback", "backtile"] {
                scratch.write(&format!("data1/gfx/menu/{name}.lmp"), &pixel);
            }
            // H2-8.7: the registered game, which plays a project's mod, Quake's pop table
            // verifying it.
            let [pak0, pak1] = hexen2_registered_paks();
            scratch.write("data1/pak0.pak", &pak0);
            scratch.write("data1/pak1.pak", &pak1);
            scratch.write(&format!("data1/{}", qs_vfs::FS_POP_PATH), &pop);
        }
        GameKind::Quake | GameKind::QuakeWorld => {
            // PAK-1: a PAK of no files, which makes the folder an install (FS-6.1).
            scratch.write(
                "id1/pak0.pak",
                &[
                    b"PACK".as_slice(),
                    &12_i32.to_le_bytes(),
                    &0_i32.to_le_bytes(),
                ]
                .concat(),
            );
        }
    }
}

/// The project of `played`'s QuakeC, with `bsp` as its map `maps/gen.bsp`.
fn project(scratch: &Scratch, played: Played, bsp: &[u8]) -> PathBuf {
    scratch.write(&format!("project/maps/{LEVEL}.bsp"), bsp);
    let sources = played.sources();
    let mut list = format!("{}\n", played.progs);
    for (name, text) in &sources {
        scratch.write(&format!("project/{name}"), text.as_bytes());
        writeln!(list, "{name}").unwrap();
    }
    scratch.write("project/progs.src", list.as_bytes());
    let module = match played.game {
        GameKind::Hexen2 => "options = [\"-Thexen2\"]\n",
        GameKind::Quake | GameKind::QuakeWorld => "",
    };
    scratch.write(
        "project/quakec.toml",
        format!(
            "[project]\nname = \"agent\"\n{}\n[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n{module}",
            played.project
        )
        .as_bytes(),
    );
    scratch.0.join("project")
}

/// A WAD of [`TEXTURES`], each a miptex of 16 by 16 (WAD2-3), so the compiled level names
/// them and the view sees its slipgate (AGPLAY-5.4).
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

/// A generated level of `played`'s classes, compiled, from `seed`.
fn level(played: Played, seed: u64) -> Vec<u8> {
    let textures: Vec<String> = TEXTURES.iter().map(|name| (*name).to_owned()).collect();
    let level = Request {
        seed,
        size: Size::Small,
        textures: &textures,
        classes: &played.classes(),
        name: LEVEL,
        roster: played.roster,
    }
    .generate()
    .unwrap();
    qs_map_bsp::Compiler::default()
        .for_game(BspFormat::from(played.game))
        .compile(&level.map.to_bytes(), Some(&wad()))
        .unwrap()
        .bsp
}

/// Plays a generated level of `played` from `seed` to its exit, by discovery.
fn plays_to_the_exit(played: Played, seed: u64) {
    let scratch = Scratch::new(&format!("{:?}-{seed}", played.game));
    install(&scratch, played);
    let project = project(&scratch, played, &level(played, seed));
    let (game, hexen2_game) = match played.game {
        GameKind::Hexen2 => (None, Some(scratch.0.clone())),
        GameKind::Quake | GameKind::QuakeWorld => (Some(scratch.0.clone()), None),
    };
    let config = PreviewConfig {
        host: None,
        app: PathBuf::from("/nowhere/app"),
        game,
        hexen2_game,
        extra: vec!["--nosound".to_owned()],
    };
    let mut play = Play::open(&project, config).unwrap();
    play.call(PLAY, json!({ "map": LEVEL })).unwrap();
    if played.game == GameKind::QuakeWorld {
        // QuakeWorld's server plays deathmatch unless told otherwise (`deathmatch` is 1 in
        // `sv_main.c`), where a monster is no foe (AGPLAY-5.5).
        for command in ["deathmatch 0", "map gen"] {
            play.call(CONSOLE, json!({ "command": command })).unwrap();
        }
    }
    let finished = Explorer::new(MOST_MOVES, Rules::Single).play(&mut play);
    assert!(
        finished.is_ok(),
        "{:?} seed {seed}: {}",
        played.game,
        finished.unwrap_err()
    );
    assert_eq!(
        finished.unwrap().restores,
        0,
        "{:?} seed {seed}: the player died on the way",
        played.game
    );
}

// spec AGPLAY-5.2: an agent that goes only where the view and the entities sent show it finishes
// a generated level, keys, doors, monsters and the exit, with the player alive, in Quake
// spec AGPLAY-5.5: it fights the foes the view names, which are in sight
#[test]
fn an_agent_finishes_a_generated_level_in_quake() {
    plays_to_the_exit(GAMES[0], SEED);
}

// spec AGPLAY-5.2: the same, in QuakeWorld
// spec AGPLAY-4.7: its walks jump from leap to leap though the client sends fewer moves than the
// host runs frames
#[test]
fn an_agent_finishes_a_generated_level_in_quakeworld() {
    plays_to_the_exit(GAMES[1], SEED);
}

// spec AGPLAY-5.2: the same, in Hexen II
// spec H2-17.9: its shots go where it turns, the move's angles rounded to the nearest step
#[test]
fn an_agent_finishes_a_generated_level_in_hexen_ii() {
    plays_to_the_exit(GAMES[2], SEED);
}
