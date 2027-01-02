// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::cast_possible_truncation,
    reason = "test code: a failed unwrap is a failed test, and the fixture's sizes are small"
)]

use std::path::{Path, PathBuf};

use qs_sim::localization::RRE_LOC_FILE;
use qs_vfs::zip::crc32;
use qs_vfs::{FS_POP_PATH, FS_POP_TABLE, LoadedFile, StdFs, Vfs};

use std::rc::Rc;

use qs_bsp::{
    BSP_LIT_MAGIC, BSP_LIT_VERSION, BspFormat, ConsolePrint, LitChoice, PathId, ent_file_names,
};

use qs_mdl::mdl::MdlRules;
use qs_render::{Dialect, MaterialFiles};

use super::files::{EntSearch, GameFiles, LocFile};
use super::materials::materials;
use super::mesh::is_external_brush_model;
use super::sound::{GameMusic, cd_sheet};
use crate::args::{Args, engine_style};
use crate::audio::{MusicFiles, MusicPlace, RootMusic};
use crate::game::tests::{game_with, quake_world_progs};
use crate::rand::Rand;

/// A game root removed when the test ends.
struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("quakec-engine-{name}-{}", std::process::id()));
        if dir.exists() {
            std::fs::remove_dir_all(&dir).unwrap();
        }
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, path: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _gone = std::fs::remove_dir_all(&self.0);
    }
}

/// A zip of `files`, each stored, as `QuakeEX.kpf` holds its members.
fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let offset = out.len() as u32;
        let mut fixed = Vec::new();
        fixed.extend_from_slice(&20_u16.to_le_bytes());
        fixed.extend_from_slice(&[0; 2]);
        fixed.extend_from_slice(&0_u16.to_le_bytes());
        fixed.extend_from_slice(&[0; 4]);
        fixed.extend_from_slice(&crc32(data).to_le_bytes());
        fixed.extend_from_slice(&(data.len() as u32).to_le_bytes());
        fixed.extend_from_slice(&(data.len() as u32).to_le_bytes());
        fixed.extend_from_slice(&(name.len() as u16).to_le_bytes());
        fixed.extend_from_slice(&[0; 2]);
        out.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
        out.extend_from_slice(&fixed);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        central.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
        central.extend_from_slice(&20_u16.to_le_bytes());
        central.extend_from_slice(&fixed);
        central.extend_from_slice(&[0; 10]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd_offset = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&[0; 2]);
    out
}

fn args(words: &[&str]) -> Args {
    let line = core::iter::once("quakec-engine")
        .chain(words.iter().copied())
        .map(str::to_owned);
    <Args as clap::Parser>::try_parse_from(engine_style(line)).unwrap()
}

fn vfs(args: &Args) -> Vfs<StdFs> {
    Vfs::new(StdFs, &args.engine(), ".").unwrap()
}

fn read(vfs: &Vfs<StdFs>, name: &str) -> Option<Vec<u8>> {
    vfs.load(name.as_bytes())
        .unwrap()
        .map(LoadedFile::into_bytes)
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

// ADR-0008: started with -basedir and -game against a game root, the host reads the mod's
// files over id1's, and the rerelease's strings from the -kpf archive outside the root
#[test]
fn the_mod_and_the_kpf_come_from_the_command_line() {
    let root = Root::new("kpf");
    // A registered game, as `gfx/pop.lmp` marks one (FS-4.2): a mod needs it (FS-4.3).
    let pop: Vec<u8> = FS_POP_TABLE.iter().flat_map(|v| v.to_be_bytes()).collect();
    root.write(&format!("game/id1/{FS_POP_PATH}"), &pop);
    root.write("game/id1/progs.dat", b"id1");
    root.write("game/id1/gfx.wad", b"id1 wad");
    root.write("game/mymod/progs.dat", b"mymod");
    let kpf = root.write(
        "elsewhere/QuakeEX.kpf",
        &zip(&[(RRE_LOC_FILE, b"$qc_test = \"from the kpf\"\n")]),
    );
    let basedir = root.0.join("game");
    let with_kpf = args(&[
        "-basedir",
        &text(&basedir),
        "-game",
        "mymod",
        "-kpf",
        &text(&kpf),
    ]);
    let files = vfs(&with_kpf);
    assert_eq!(read(&files, "progs.dat").as_deref(), Some(&b"mymod"[..]));
    assert_eq!(read(&files, "gfx.wad").as_deref(), Some(&b"id1 wad"[..]));
    let strings = with_kpf.localization(&files).unwrap().unwrap();
    assert_eq!(strings, b"$qc_test = \"from the kpf\"\n");

    // Without -kpf the root has no QuakeEX.kpf: no strings.
    let without = args(&["-basedir", &text(&basedir), "-game", "mymod"]);
    assert_eq!(without.localization(&vfs(&without)).unwrap(), None);

    // A -kpf file that does not exist is an error, not silence.
    let missing = root.0.join("nowhere.kpf");
    let bad = args(&["-basedir", &text(&basedir), "-kpf", &text(&missing)]);
    assert!(bad.localization(&vfs(&bad)).is_err());

    // The search path's own copy comes first, as LOC_LoadFile reads it (RRE-1.10).
    root.write(
        &format!("game/mymod/{RRE_LOC_FILE}"),
        b"$qc_test = \"loose\"\n",
    );
    let files = vfs(&with_kpf);
    assert_eq!(
        with_kpf.localization(&files).unwrap().unwrap(),
        b"$qc_test = \"loose\"\n"
    );
}

// spec PHYS-13.6: a save's name stays under the game directory, `.sav` added when it has no
// extension, as `sprintf ("%s/%s", com_gamedir, name)` keeps it
#[test]
fn a_save_stays_in_the_game_directory() {
    let args = args(&["-basedir", "/q", "-game", "mod"]);
    assert_eq!(args.save_path("s1"), Path::new("/q/mod/s1.sav"));
    assert_eq!(args.save_path("s1.txt"), Path::new("/q/mod/s1.txt"));
    let absolute = args.save_path("/etc/x");
    assert!(absolute.starts_with("/q/mod"), "{absolute:?}");
    assert_eq!(absolute, Path::new("/q/mod//etc/x.sav"));
    let plain = self::args(&["-basedir", "/q"]).save_path("s1");
    assert_eq!(plain, Path::new("/q/id1/s1.sav"));
}

// spec REND-1.9: an entity showing a BSP of its own is drawn from it, the health and ammo boxes
// of `maps/b_*.bsp` too; the map's own BSP is the world, and a model or submodel is not a BSP
#[test]
fn boxes_and_barrels_are_external_brush_models() {
    let world = "maps/e4m6.bsp";
    assert!(is_external_brush_model("maps/b_bh25.bsp", world));
    assert!(is_external_brush_model("maps/b_explob.bsp", world));
    assert!(!is_external_brush_model(world, world));
    assert!(!is_external_brush_model("progs/player.mdl", world));
    assert!(!is_external_brush_model("*1", world));
}

// No spec statement: the client's `rand ()` is C's linear congruential generator, its value
// the 31 bits below the top one of each step
#[test]
fn rand_steps_as_cs_does() {
    use qs_client::Random as _;
    let mut rand = Rand::new();
    assert_eq!(
        [rand.rand(), rand.rand(), rand.rand()],
        [551_763_795, 1_262_442_611, 331_412_042]
    );
}

/// The game directories (FS-1.13) of a registered game root's filesystem started with `words`.
fn game_names(root: &Root, words: &[&str]) -> Vec<String> {
    let basedir = text(&root.0);
    let mut line = vec!["-basedir", basedir.as_str()];
    line.extend_from_slice(words);
    vfs(&args(&line)).game_names().to_vec()
}

/// A registered game root, as `gfx/pop.lmp` marks one (FS-4.2): a mod needs it (FS-4.3).
fn registered(name: &str) -> Root {
    let root = Root::new(name);
    let pop: Vec<u8> = FS_POP_TABLE.iter().flat_map(|v| v.to_be_bytes()).collect();
    root.write(&format!("id1/{FS_POP_PATH}"), &pop);
    root
}

// spec CLIENT-3.4: a game directory named hipnotic or quoth in any letter case is Hipnotic's
// client and server, rogue Rogue's, from -hipnotic, -rogue, -game or the words after --; any
// other name is id's
#[test]
fn a_mission_pack_directory_chooses_the_game() {
    use qs_client::MissionPacks;
    use qs_sim::GameKind;
    let root = registered("mission-pack");
    let game = |words: &[&str]| MissionPacks::for_game_dirs(&game_names(&root, words));
    for name in [
        "hipnotic", "HIPNOTIC", "Hipnotic", "hIpNoTiC", "quoth", "Quoth",
    ] {
        let chosen = game(&["-game", name]);
        assert_eq!(chosen, MissionPacks::Hipnotic, "{name}");
        assert_eq!(chosen.server(), GameKind::MissionPack, "{name}");
    }
    for name in ["rogue", "ROGUE", "Rogue"] {
        let chosen = game(&["-game", name]);
        assert_eq!(chosen, MissionPacks::Rogue, "{name}");
        assert_eq!(chosen.server(), GameKind::MissionPack, "{name}");
    }
    for name in ["id1", "mymod", "hipnotic2", "hip", "rogues", "ad"] {
        let chosen = game(&["-game", name]);
        assert_eq!(chosen, MissionPacks::Standard, "{name}");
        assert_eq!(chosen.server(), GameKind::Standard, "{name}");
    }
    assert_eq!(game(&[]), MissionPacks::Standard);
    assert_eq!(game(&["-hipnotic"]), MissionPacks::Hipnotic);
    assert_eq!(game(&["--rogue"]), MissionPacks::Rogue);
    assert_eq!(game(&["-rogue", "-hipnotic"]), MissionPacks::HipnoticRogue);
    assert_eq!(
        game(&["-game", "rogue", "-game", "hipnotic"]),
        MissionPacks::HipnoticRogue
    );
    assert_eq!(
        game(&["-hipnotic", "-game", "hipnotic"]),
        MissionPacks::Hipnotic
    );
    // A mod over a mission pack keeps the pack's game, as each -game adds its directory.
    assert_eq!(
        game(&["-game", "rogue", "-game", "mymod"]),
        MissionPacks::Rogue
    );
    assert_eq!(
        game(&["-game", "mymod", "-game", "Hipnotic"]),
        MissionPacks::Hipnotic
    );
    // The words after `--` mount what they name, so they choose the game too.
    assert_eq!(game(&["--", "-rogue"]), MissionPacks::Rogue);
    assert_eq!(game(&["--", "-game", "hipnotic"]), MissionPacks::Hipnotic);
}

// spec SND-6.5: GOG's gamea.cue is Scourge of Armagon's CD and gamed.cue Dissolution of
// Eternity's, by the engine's switch or the game's directory; any other game plays game.cue
#[test]
fn each_mission_pack_plays_its_own_cd() {
    let root = registered("cd-sheet");
    let sheet = |words: &[&str]| cd_sheet(&game_names(&root, words));
    assert_eq!(sheet(&["--hipnotic"]), "gamea.cue");
    assert_eq!(sheet(&["-game", "hipnotic"]), "gamea.cue");
    assert_eq!(sheet(&["--rogue"]), "gamed.cue");
    assert_eq!(sheet(&["-game", "Rogue"]), "gamed.cue");
    assert_eq!(sheet(&["--", "-rogue"]), "gamed.cue");
    assert_eq!(sheet(&[]), "game.cue");
    assert_eq!(sheet(&["-game", "mymod"]), "game.cue");
    assert_eq!(
        sheet(&["-game", "quoth"]),
        "game.cue",
        "Quoth has no CD of its own"
    );
    // A mod over a mission pack plays the pack's CD, and Scourge of Armagon's with both.
    assert_eq!(sheet(&["-game", "hipnotic", "-game", "mymod"]), "gamea.cue");
    assert_eq!(sheet(&["-rogue", "-hipnotic"]), "gamea.cue");
}

// spec PHYS-13.14: only a new host with no startup script ends on its level's stop; the
// window's and a later level's go on with the server stopped
#[test]
fn only_a_bare_host_ends_on_a_stopped_spawn() {
    use super::{LevelHost, Startup};
    assert!(LevelHost::New(Startup::Bare).ends_on_stop());
    assert!(!LevelHost::New(Startup::Script).ends_on_stop());
}

// spec H2-27.7: Hexen II's saves are in data1 with no game directory given
#[test]
fn the_save_directory_is_the_games_base_directory() {
    let hexen2 = args(&["--definition", "hexen2", "-basedir", "/g"]);
    assert_eq!(hexen2.hexen2_save_dir("s0"), Path::new("/g/data1/s0"));
    let pack = args(&[
        "--definition",
        "hexen2",
        "-basedir",
        "/g",
        "-game",
        "portals",
    ]);
    assert_eq!(pack.hexen2_save_dir("s0"), Path::new("/g/portals/s0"));
}

// spec H2-27.15: with no map given, Hexen II opens at its menu over demo1, with no level
// running; Quake starts `start`; a map given is entered under either
#[test]
fn the_first_level_follows_the_game_and_the_map_given() {
    use super::Opening;
    assert_eq!(
        args(&["--definition", "hexen2"]).first_level(),
        ("demo1".to_owned(), Opening::Menu)
    );
    assert_eq!(
        args(&[]).first_level(),
        ("start".to_owned(), Opening::Level)
    );
    assert_eq!(
        args(&["--definition", "quakeworld"]).first_level(),
        ("start".to_owned(), Opening::Level)
    );
    assert_eq!(
        args(&["--definition", "hexen2", "keep1"]).first_level(),
        ("keep1".to_owned(), Opening::Level)
    );
}

/// A folder that FTE knows as Quake's, with `files`.
fn quake(name: &str, files: &[(&str, &[u8])]) -> Root {
    let root = Root::new(name);
    root.write("id1/pak0.pak", b"");
    for (path, bytes) in files {
        root.write(path, bytes);
    }
    root
}

/// The arguments of FTE's engine playing `root`'s game, with `more`.
fn fte_args(root: &Root, more: &[&str]) -> Args {
    let base = root.path().to_str().unwrap();
    args(&[&["--engine", "fteqw", "-basedir", base], more].concat())
}

// spec FTEBI-53.7: with no map given FTE opens on the first of its maps that is there, and on
// `start`, which then fails, when it has none.
#[test]
fn ftes_first_level_is_one_that_is_there() {
    let files: [(&str, &[u8]); 1] = [("id1/maps/c0a0.bsp", b"")];
    let level = |root: &Root, more: &[&str]| fte_args(root, more).first_level().0;
    let root = quake("fte-first", &files);
    assert_eq!(level(&root, &[]), "c0a0");
    assert_eq!(level(&root, &["mine"]), "mine");
    assert_eq!(level(&quake("fte-none", &[]), &[]), "start");
}

// spec FTEBI-53.7: Hexen II opens its menu over FTE's first map, unless a map is named or there is
// no window for a menu.
#[test]
fn hexen2_under_fte_opens_its_menu() {
    use super::Opening;
    let root = Root::new("fte-hexen2");
    root.write("data1/pak0.pak", b"");
    root.write("data1/maps/demo1.bsp", b"");
    let opening = |more: &[&str]| {
        let words = [&["--definition", "hexen2"], more].concat();
        fte_args(&root, &words).first_level()
    };
    assert_eq!(opening(&[]), ("demo1".to_owned(), Opening::Menu));
    assert_eq!(opening(&["keep1"]), ("keep1".to_owned(), Opening::Level));
    let headless = opening(&["--headless", "-bridge", "b.sock"]);
    assert_eq!(headless, ("demo1".to_owned(), Opening::Level));
}

// spec FTEBI-53.9: under FTE `default.cfg` is the game's own, as under GLQuake's look; Quake's
// other looks have the host's keys, and Hexen II's have both.
// spec H2-28.1: uHexen2's look, Hexen II's own, takes the same bindings.
#[test]
fn each_engine_and_look_has_its_default_keys() {
    use crate::keys::DefaultKeys;
    let keys = |words: &[&str]| args(words).default_keys();
    assert_eq!(keys(&["--engine", "fteqw"]), DefaultKeys::TheGames);
    assert_eq!(keys(&["--look", "glquake"]), DefaultKeys::TheGames);
    assert_eq!(keys(&[]), DefaultKeys::Ours);
    let hexen2 = ["--definition", "hexen2"];
    assert_eq!(keys(&hexen2), DefaultKeys::Both);
    let look = [&hexen2[..], &["--look", "quakespasm"]].concat();
    assert_eq!(keys(&look), DefaultKeys::Both);
}

// spec FTEBI-53.9: each mod of FTE's keeps its settings in a file of its own.
#[test]
fn each_fte_mod_keeps_its_own_settings() {
    let file = |words: &[&str]| {
        let path = args(words).config_path().unwrap();
        path.file_name().unwrap().to_str().unwrap().to_owned()
    };
    let fte = ["--engine", "fteqw", "-basedir", "/games/My Quake"];
    let with = |more: &[&str]| file(&[&fte[..], more].concat());
    assert_eq!(with(&[]), "quakec-engine-fteqw-my_quake.cfg");
    let two = ["-game", "one", "-game", "Two.5"];
    assert_eq!(with(&two), "quakec-engine-fteqw-two_5.cfg");
    assert_eq!(file(&["-game", "one"]), "quakec-engine.cfg");
}

// spec FTEBI-53.10: the program's header says which game it is, whatever `--definition` says, and
// only under FTE.
#[test]
fn a_programs_header_names_its_game() {
    use qc_progs::Game;
    let progs = quake_world_progs();
    let root = quake("fte-header", &[("mod/progs.dat", &progs)]);
    let args = fte_args(&root, &["-game", "mod"]);
    assert_eq!(args.profile.game(), Game::Quake);
    let told = args.of_its_program();
    assert_eq!(told.profile.game(), Game::QuakeWorld);
    assert_eq!(told.profile.engine(), args.profile.engine());

    let base = root.path().to_str().unwrap();
    let own = self::args(&["-basedir", base, "-game", "mod"]);
    assert_eq!(own.of_its_program().profile, own.profile);
    let missing = fte_args(&root, &[]);
    assert_eq!(missing.of_its_program().profile, missing.profile);
}

// spec H2-27.15: a headless Hexen II host, with no menu to pick a class from, starts demo1 as
// a new game when no map is given
#[test]
fn a_headless_hexen2_host_with_no_map_starts_demo1() {
    use super::Opening;
    assert_eq!(
        args(&["--definition", "hexen2", "--headless", "-bridge", "b.sock"]).first_level(),
        ("demo1".to_owned(), Opening::Level)
    );
}

// spec H2-2.2: a Hexen II host runs Hexen II's progs on one slot, as Quake's, unless
// `-listen` asks for more
#[test]
fn a_hexen2_host_runs_hexen2s_progs() {
    let hexen2 = args(&["--definition", "hexen2"]);
    assert_eq!(hexen2.profile.game(), qc_progs::Game::Hexen2);
    assert_eq!(hexen2.maxplayers(), qs_sim::MaxPlayers::SINGLE);
    let listen = args(&["--definition", "hexen2", "-listen", "4"]);
    assert_eq!(listen.maxplayers().get(), 4);
    assert!(
        hexen2.startup_text(None, None, Vec::new()).is_empty(),
        "no QuakeWorld warning"
    );
    assert!(!hexen2.reads_first_level_again(None));
}

// spec QW-15.8: a new QuakeWorld host started with `-game` runs `gamedir` with the last one
// before the first level, ahead of the startup text, whose `wait` would hold it past the spawn;
// a Quake host, or one with no `-game`, runs nothing
#[test]
fn a_quake_world_host_runs_gamedir_for_its_game() {
    let world = args(&[
        "--definition",
        "quakeworld",
        "-game",
        "ctf",
        "-game",
        "fortress",
    ]);
    let gamedir = world.quake_world_gamedir(None);
    assert_eq!(gamedir.as_deref(), Some("fortress"));
    assert_eq!(
        world.startup_text(None, gamedir.as_deref(), b"exec x.cfg\nwait\n".to_vec()),
        b"gamedir \"fortress\"\nexec x.cfg\nwait\n\ncl_warncmd 1\n"
    );
    for words in [&["-game", "fortress"][..], &["--definition", "quakeworld"]] {
        let host = args(words);
        let gamedir = host.quake_world_gamedir(None);
        assert_eq!(gamedir, None);
        assert!(
            !host
                .startup_text(None, gamedir.as_deref(), Vec::new())
                .starts_with(b"gamedir"),
            "{words:?}"
        );
    }
}

// spec QW-15.11: a new QuakeWorld host sets cl_warncmd 1 after its startup text; a Quake host
// adds nothing
#[test]
fn a_quake_world_host_warns_after_its_startup() {
    let world = args(&["--definition", "quakeworld"]);
    assert_eq!(
        world.startup_text(None, None, b"exec quake.rc".to_vec()),
        b"exec quake.rc\ncl_warncmd 1\n"
    );
    assert!(args(&[]).startup_text(None, None, Vec::new()).is_empty());
}

// spec QW-15.8: a QuakeWorld host's first level is read again when the startup text leaves a
// game directory other than the one it was read through, `id1` and `qw` adding none; never a
// Quake host's
#[test]
fn a_startup_gamedir_reads_the_first_level_again() {
    let plain = args(&["--definition", "quakeworld"]);
    assert!(!plain.reads_first_level_again(None));
    assert!(plain.reads_first_level_again(Some("fortress")));
    let fortress = args(&["--definition", "quakeworld", "-game", "fortress"]);
    assert!(!fortress.reads_first_level_again(Some("fortress")));
    assert!(fortress.reads_first_level_again(None));
    for dir in ["qw", "id1"] {
        assert!(!args(&["--definition", "quakeworld", "-game", dir]).reads_first_level_again(None));
    }
    assert!(!args(&[]).reads_first_level_again(Some("fortress")));
}

/// A search path of two game directories, the mod's (element 0) over `id1`'s (element 1), with
/// `files` each a name, its bytes and the element it is found in.
fn two_directories(files: Vec<(String, Vec<u8>, usize)>) -> GameFiles {
    let files = Rc::new(files);
    let found = Rc::clone(&files);
    GameFiles {
        read: Rc::new(move |name: &str| {
            files
                .iter()
                .find(|(n, _, _)| n == name)
                .map(|(_, bytes, _)| bytes.clone())
        }),
        rank: Rc::new(move |name: &str| {
            found
                .iter()
                .find(|(n, _, _)| n == name)
                .map(|(_, _, element)| *element)
        }),
        path_ids: vec![PathId::FIRST.next(), PathId::FIRST],
        rules: MdlRules::Quake,
        formats: qc_progs::ModelFormats::Id,
        format: BspFormat::Quake,
        liquids: qs_render::Liquids::Quake,
    }
}

const MOD: usize = 0;
const ID1: usize = 1;

// spec BSP-19.1: the `.ent` file named with the lump's CRC is tried first, then the plain one
// spec BSP-19.2: the first `.ent` found is ignored from a game directory of lower priority than
// the BSP's, and the second is then not tried
#[test]
fn an_ent_file_is_taken_by_name_and_game_directory() {
    let lump = b"{\n\"classname\" \"worldspawn\"\n}\n\0";
    let [crc, plain] = ent_file_names("maps/e1m1.bsp", lump);
    let bsp = ("maps/e1m1.bsp".to_owned(), Vec::new(), MOD);
    let ent = |name: &str, text: &[u8], element| (name.to_owned(), text.to_vec(), element);
    let files = two_directories(vec![
        bsp.clone(),
        ent(&crc, b"crc", MOD),
        ent(&plain, b"plain", MOD),
    ]);
    assert_eq!(
        files
            .external_entities(EntSearch::QuakeSpasm, "maps/e1m1.bsp", lump)
            .text
            .as_deref(),
        Some(&b"crc"[..])
    );
    let files = two_directories(vec![bsp.clone(), ent(&plain, b"plain", ID1)]);
    assert_eq!(
        files
            .external_entities(EntSearch::QuakeSpasm, "maps/e1m1.bsp", lump)
            .text,
        None
    );
    let files = two_directories(vec![
        bsp.clone(),
        ent(&crc, b"crc", ID1),
        ent(&plain, b"plain", MOD),
    ]);
    assert_eq!(
        files
            .external_entities(EntSearch::QuakeSpasm, "maps/e1m1.bsp", lump)
            .text,
        None,
        "the plain file is not tried"
    );
    let files = two_directories(vec![
        ("maps/e1m1.bsp".to_owned(), Vec::new(), ID1),
        ent(&plain, b"plain", MOD),
    ]);
    assert_eq!(
        files
            .external_entities(EntSearch::QuakeSpasm, "maps/e1m1.bsp", lump)
            .text
            .as_deref(),
        Some(&b"plain"[..]),
        "a mod's file over the base game's map"
    );
    let files = two_directories(vec![bsp]);
    assert_eq!(
        files
            .external_entities(EntSearch::QuakeSpasm, "maps/e1m1.bsp", lump)
            .text,
        None
    );
}

// spec BSP-19.4: `Mod_LoadEntities` prints each name it tries through `Con_DPrintf2`, then
// the file it loads or ignores through `Con_DPrintf`
#[test]
fn an_ent_file_prints_what_it_tries() {
    let lump = b"{\n\"classname\" \"worldspawn\"\n}\n\0";
    let [crc, plain] = ent_file_names("maps/e1m1.bsp", lump);
    let bsp = ("maps/e1m1.bsp".to_owned(), Vec::new(), MOD);
    let tried = |name: &str| (ConsolePrint::Verbose, format!("trying to load {name}"));
    let files = two_directories(vec![bsp.clone()]);
    assert_eq!(
        files
            .external_entities(EntSearch::QuakeSpasm, "maps/e1m1.bsp", lump)
            .printed,
        [tried(&crc), tried(&plain)]
    );
    let files = two_directories(vec![bsp.clone(), (plain.clone(), b"plain".to_vec(), MOD)]);
    assert_eq!(
        files
            .external_entities(EntSearch::QuakeSpasm, "maps/e1m1.bsp", lump)
            .printed,
        [
            tried(&crc),
            tried(&plain),
            (
                ConsolePrint::Developer,
                format!("Loaded external entity file {plain}")
            )
        ]
    );
    let files = two_directories(vec![bsp, (crc.clone(), b"crc".to_vec(), ID1)]);
    assert_eq!(
        files
            .external_entities(EntSearch::QuakeSpasm, "maps/e1m1.bsp", lump)
            .printed,
        [
            tried(&crc),
            (
                ConsolePrint::Developer,
                format!("ignored {crc} from a gamedir with lower priority")
            )
        ]
    );
}

// spec H2-10.4: uHexen2 tries `<map>.ent` alone, printing its name as a developer line, and
// ignores it from a game directory of lower priority than the BSP's
#[test]
fn hexen2_takes_the_plain_ent_file() {
    let lump = b"{\n\"classname\" \"worldspawn\"\n}\n\0";
    let [crc, plain] = ent_file_names("maps/demo1.bsp", lump);
    assert_eq!(plain, "maps/demo1.ent");
    let bsp = ("maps/demo1.bsp".to_owned(), Vec::new(), MOD);
    let ent = |name: &str, text: &[u8], element| (name.to_owned(), text.to_vec(), element);
    let tried = (ConsolePrint::Developer, format!("trying to load {plain}"));
    let files = two_directories(vec![bsp.clone(), ent(&crc, b"crc", MOD)]);
    let found = files.external_entities(EntSearch::Hexen2, "maps/demo1.bsp", lump);
    assert_eq!(found.text, None, "no name with the lump's CRC");
    assert_eq!(found.printed, core::slice::from_ref(&tried));
    let files = two_directories(vec![bsp.clone(), ent(&plain, b"plain", MOD)]);
    let found = files.external_entities(EntSearch::Hexen2, "maps/demo1.bsp", lump);
    assert_eq!(found.text.as_deref(), Some(&b"plain"[..]));
    assert_eq!(
        found.printed,
        [
            tried.clone(),
            (
                ConsolePrint::Developer,
                format!("Loaded external entity file {plain}")
            )
        ]
    );
    let files = two_directories(vec![bsp, ent(&plain, b"plain", ID1)]);
    let found = files.external_entities(EntSearch::Hexen2, "maps/demo1.bsp", lump);
    assert_eq!(found.text, None);
    assert_eq!(
        found.printed,
        [
            tried,
            (
                ConsolePrint::Developer,
                format!("ignored {plain} from a gamedir with lower priority")
            )
        ]
    );
}

/// A `.vis` file of one entry for `name`, its visibility 1 byte and its leaves the 28 bytes
/// of one leaf.
fn vis_file(name: &[u8]) -> Vec<u8> {
    let mut file = name.to_vec();
    file.resize(32, 0);
    let data: Vec<u8> = [
        &1_i32.to_le_bytes()[..],
        &[0],
        &28_i32.to_le_bytes(),
        &[0; 28],
    ]
    .concat();
    file.extend_from_slice(&i32::try_from(data.len()).unwrap().to_le_bytes());
    file.extend(data);
    file
}

// spec BSP-26.1: `maps/<map>.vis`, else `<game directory>.vis`, is opened for the map
// spec BSP-26.3: the search prints each step through `Con_DPrintf`, a file of lower priority
// than the map's is ignored, and a file with no entry for the map gives none
#[test]
fn an_external_vis_file_is_searched_for_the_map() {
    let bsp = ("maps/e1m1.bsp".to_owned(), Vec::new(), MOD);
    let search = |files| two_directories(files).external_vis("maps/e1m1.bsp", "/q/fortress");
    let trying = "trying to open external vis file";
    let not_found = "maps/e1m1.vis not found, trying fortress.vis";
    let none = search(vec![bsp.clone()]);
    assert_eq!(none.file, None);
    assert_eq!(none.printed, [trying, not_found, "external vis not found"]);
    let map = search(vec![
        bsp.clone(),
        ("maps/e1m1.vis".to_owned(), vis_file(b"e1m1.bsp"), MOD),
    ]);
    assert!(map.file.is_some());
    assert_eq!(
        map.printed,
        [
            trying,
            "Found external VIS maps/e1m1.vis",
            "found valid external .vis file for map"
        ]
    );
    let game = search(vec![
        bsp.clone(),
        ("fortress.vis".to_owned(), vis_file(b"E1M1.BSP"), MOD),
    ]);
    assert!(game.file.is_some());
    assert_eq!(
        game.printed,
        [
            trying,
            not_found,
            "Found external VIS fortress.vis",
            "found valid external .vis file for map"
        ]
    );
    let lower = search(vec![
        bsp.clone(),
        ("maps/e1m1.vis".to_owned(), vis_file(b"e1m1.bsp"), ID1),
    ]);
    assert_eq!(lower.file, None);
    assert_eq!(
        lower.printed,
        [
            trying,
            "ignored maps/e1m1.vis from a gamedir with lower priority"
        ]
    );
    let other = search(vec![
        bsp,
        ("maps/e1m1.vis".to_owned(), vis_file(b"e1m2.bsp"), MOD),
    ]);
    assert_eq!(other.file, None);
    assert_eq!(
        other.printed,
        [
            trying,
            "Found external VIS maps/e1m1.vis",
            "e1m1.bsp not found in maps/e1m1.vis"
        ]
    );
}

// spec WAD3-4.1: the world's WADs are read only while `external_textures` is set, from its
// `wad` key
// spec WAD3-4.2: each name's file is read, else the same under `gfx/`, in the key's order
#[test]
fn the_world_reads_the_wads_its_key_names() {
    let file = |name: &str, bytes: &[u8]| (name.to_owned(), bytes.to_vec(), MOD);
    let files = two_directories(vec![
        file("gfx/aa.wad", b"gfx a"),
        file("bb.wad", b"b"),
        file("gfx/bb.wad", b"gfx b"),
    ]);
    let world = b"{\n\"_wad\" \"c:/quake/aa.wad;sub\\bb;missing\"\n}\n";
    let read = files.world_wads(world, Some(1.0));
    assert_eq!(read, [b"gfx a".to_vec(), b"b".to_vec()]);
    assert!(files.world_wads(world, Some(0.0)).is_empty());
    assert!(files.world_wads(world, None).is_empty());
    assert!(files.world_wads(b"{\n}\n", Some(1.0)).is_empty());
}

// spec BSP-18.4: a `.lit` from a game directory of lower priority than the BSP's is ignored
#[test]
fn a_lit_file_from_a_lower_game_directory_is_ignored() {
    let lighting_len = 2;
    let mut lit = BSP_LIT_MAGIC.to_vec();
    lit.extend_from_slice(&BSP_LIT_VERSION.to_le_bytes());
    lit.extend_from_slice(&[9; 6]);
    let choice = |bsp, found| {
        let files = two_directories(vec![
            ("maps/e1m1.bsp".to_owned(), Vec::new(), bsp),
            ("maps/e1m1.lit".to_owned(), lit.clone(), found),
        ]);
        let bytes = files.read("maps/e1m1.lit");
        matches!(
            files.lit_choice(
                ("maps/e1m1.bsp", "maps/e1m1.lit"),
                lighting_len,
                bytes.as_deref()
            ),
            LitChoice::Used(_)
        )
    };
    assert!(choice(MOD, MOD));
    assert!(choice(ID1, MOD));
    assert!(!choice(MOD, ID1));
}

// spec H2-26.6: a music file the search path finds but does not read plays from the install's
// own `music/`, and a name only the install has is ranked below the search path (H2-18.15)
#[test]
fn music_the_search_path_does_not_read_plays_from_the_install_root() {
    let root = Root::new("music-fallback");
    root.write("music/Track02.ogg", b"root");
    let music = GameMusic {
        read: Rc::new(|_: &str| None),
        rank: Rc::new(|name: &str| (name == "music/track02.ogg").then_some(0)),
        path_ids: vec![PathId::FIRST],
        root: RootMusic::open(qc_progs::Game::Hexen2, &root.0),
    };
    assert_eq!(
        music.place("music/track02.ogg"),
        Some(MusicPlace::SearchPath(PathId::FIRST))
    );
    assert_eq!(
        music.read("music/track02.ogg").as_deref(),
        Some(&b"root"[..])
    );
    assert_eq!(
        music.place("music/TRACK02.OGG"),
        Some(MusicPlace::InstallRoot)
    );
    assert_eq!(music.place("music/track03.ogg"), None);
    assert_eq!(music.read("music/track03.ogg"), None);
}

// spec BSP-19.1: Quake's server takes the `.ent` file QuakeSpasm finds
// spec H2-10.4: Hexen II's takes the one uHexen2 finds, and QuakeWorld's only the lump
#[test]
fn each_game_searches_for_its_own_ent_file() {
    assert_eq!(
        EntSearch::from(qc_progs::Game::Quake),
        EntSearch::QuakeSpasm
    );
    assert_eq!(EntSearch::from(qc_progs::Game::Hexen2), EntSearch::Hexen2);
    let lump = b"{\n\"classname\" \"worldspawn\"\n}\n\0";
    let [crc, plain] = ent_file_names("maps/demo1.bsp", lump);
    let bsp = ("maps/demo1.bsp".to_owned(), Vec::new(), MOD);
    let files = two_directories(vec![
        bsp,
        (crc, b"crc".to_vec(), MOD),
        (plain, b"plain".to_vec(), MOD),
    ]);
    let search = EntSearch::from(qc_progs::Game::QuakeWorld);
    assert_eq!(search, EntSearch::Lump);
    let found = files.external_entities(search, "maps/demo1.bsp", lump);
    assert_eq!(found.text, None, "QuakeWorld reads no .ent file");
    assert!(found.printed.is_empty(), "and tries none");
}

/// Loads `map` from the command line `words`, answering why it did not.
fn load_error(words: &[&str], map: &str) -> String {
    let args = args(words);
    match args.load_map(super::LevelRequest::new(
        map,
        super::LevelHost::New(super::Startup::Bare),
    )) {
        Ok(_) => String::from("loaded"),
        Err(error) => error.to_string(),
    }
}

// spec CLIENT-12.3: a search path that does not open says why in the game filesystem's own
// words, never as the name of its error (L-187)
#[test]
fn a_search_path_that_does_not_open_says_why_in_words() {
    let root = Root::new("h2-no-mission-pack");
    root.write("data1/readme.txt", b"");
    let base = text(&root.0);
    let words = [
        "-basedir",
        &base,
        "--definition",
        "hexen2",
        "--",
        "-portals",
    ];
    let expected = Vfs::hexen2(StdFs, &args(&words).engine(), ".")
        .unwrap_err()
        .to_string();
    let said = load_error(&words, "demo1");
    assert!(said.contains(&expected), "{said}");
    assert!(!said.contains("Hexen2("), "{said}");
}

// spec CLIENT-12.3: a file on none of the search path's folders names the folders searched, not
// the host's -basedir option a modder in the IDE never set (L-188)
#[test]
fn a_file_the_search_path_lacks_names_the_folders_searched() {
    let root = Root::new("no-palette");
    root.write("id1/readme.txt", b"");
    let base = text(&root.0);
    let said = load_error(&["-basedir", &base], "start");
    assert!(
        said.contains("gfx/palette.lmp is in none of the folders"),
        "{said}"
    );
    assert!(said.contains("id1"), "{said}");
    assert!(!said.contains("--basedir"), "{said}");
}

// spec H2-8.11: a Hexen II host given two -game folders says it takes one
#[test]
fn a_hexen2_host_refuses_a_second_game_folder() {
    let root = Root::new("h2-two-games");
    root.write("data1/readme.txt", b"");
    let base = text(&root.0);
    let words = ["-basedir", &base, "-game", "portals", "-game", "mine"];
    let said = load_error(&[&words[..], &["--definition", "hexen2"]].concat(), "demo1");
    assert!(
        said.contains("Hexen II takes one -game folder, not portals and mine"),
        "{said}"
    );
}

// spec RRE-1.11: the line telling of keys with no text names how many, the first, the file, and
// whether the file was found
#[test]
fn keys_with_no_text_are_told_of() {
    let missing = LocFile::Missing.missing_keys_line(3, "$qc_need_gold_keycard");
    for part in [
        "3 ",
        "$qc_need_gold_keycard",
        RRE_LOC_FILE,
        "no ",
        "print as they are",
    ] {
        assert!(missing.contains(part), "{part}: {missing}");
    }
    let found = LocFile::Found.missing_keys_line(1, "$qc_x");
    assert!(found.contains("have no text in"), "{found}");
    assert!(!found.contains("was found"), "{found}");
}

// spec FTEMAT-2.1: the game's scripts are those of its four folders, and ask for its settings
// spec FTEMAT-2.5: an engine that does not read FTE's models has none
#[test]
fn a_games_scripts_are_read_from_its_folders() {
    use qc_progs::ModelFormats;

    let root = quake("scripts", &[]);
    for (path, text) in [
        ("id1/scripts/common.rscript", b"d { }"),
        ("id1/scripts/Common.SHADER", b"c { }"),
        ("id1/shaders/one.shader", b"b { }"),
        ("id1/materials/one.mtr", b"a { }"),
        ("id1/materials/one.shader", b"e { }"),
        ("id1/scripts/more/two.shader", b"f { }"),
        ("id1/one.shader", b"g { }"),
        ("id1/scriptsone.shader", b"h { }"),
    ] {
        root.write(path, text);
    }
    let files = fte_args(&root, &[]).search_path(None).unwrap();
    let (mut game, _session) = game_with("");
    game.set_setting("sv_gravity", 321.0);

    let mut wanted = MaterialFiles::default();
    for (text, dialect) in [
        ("a { }", Dialect::Doom3),
        ("b { }", Dialect::Quake3),
        ("c { }", Dialect::Quake3),
        ("d { }", Dialect::Quake3),
    ] {
        wanted.add(text.into(), dialect);
    }
    let of = |formats| materials(&files, formats, game.world());
    assert_ne!(of(ModelFormats::Fte), wanted);
    wanted.follow_settings(game.world().settings());
    assert!(
        game.world()
            .settings()
            .any(|one| one == ("sv_gravity", "321.000000"))
    );
    assert_eq!(of(ModelFormats::Fte), wanted);
    assert_eq!(of(ModelFormats::Id), MaterialFiles::default());
}
