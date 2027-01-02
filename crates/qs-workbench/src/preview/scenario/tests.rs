// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::path::{Path, PathBuf};

use qc_edict::system::SystemDefs;
use qc_progs::{Engine, Game, GameProfile};
use qc_project::MemoryLoader;
use qs_sim::scenario::Scenario;

use super::{ScenarioRunError, image_path};
use crate::map::full_build::tests::compiled_room;
use crate::preview::{Preview, PreviewConfig, PreviewError};
use crate::vm_run::tests::system_defs;
use crate::vm_run::tests::system_defs_of;
use crate::{Config, Workbench};

/// A fresh directory for the test `name`.
fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "qs-workbench-scenario-{name}-{}",
        std::process::id()
    ));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn preview() -> Preview {
    Preview::new(PreviewConfig {
        host: None,
        app: PathBuf::from("/nowhere/app"),
        game: Some(PathBuf::from("/nowhere/game")),
        hexen2_game: None,
        extra: Vec::new(),
    })
}

// spec SCN-2.6: a screenshot is written beside its scenario as <scenario>-<name>.png
#[test]
fn a_screenshot_is_named_after_its_scenario() {
    assert_eq!(
        image_path(Path::new("/p/scenarios/bounce.scenario"), "hall"),
        PathBuf::from("/p/scenarios/bounce-hall.png")
    );
    assert_eq!(
        image_path(Path::new("bounce"), "a-1"),
        PathBuf::from("bounce-a-1.png")
    );
}

// spec SCN-2.6: scenario.run reads the file first, refusing one it cannot read or that does
// not read as SCN-1 says, with its path, then needs a project that builds
#[test]
fn a_scenario_is_read_before_the_project_builds() {
    let root = dir("read");
    let mut workbench = Workbench::new(MemoryLoader::new(), Config::default());
    let missing = root.join("missing.scenario");
    let error = preview()
        .run_scenario(&mut workbench, &missing)
        .unwrap_err();
    assert!(matches!(error, ScenarioRunError::Read(..)), "{error}");
    assert!(error.to_string().contains("missing.scenario"));
    let bad = root.join("bad.scenario");
    std::fs::write(&bad, "map a\nfly\n").unwrap();
    let error = preview().run_scenario(&mut workbench, &bad).unwrap_err();
    assert!(matches!(error, ScenarioRunError::Parse(..)), "{error}");
    assert!(
        error.to_string().ends_with("line 2: unknown line"),
        "{error}"
    );
    let good = root.join("good.scenario");
    std::fs::write(&good, "map start\nframes 1\n").unwrap();
    let error = preview().run_scenario(&mut workbench, &good).unwrap_err();
    assert!(
        matches!(error, ScenarioRunError::Preview(PreviewError::Build(_))),
        "{error}"
    );
}

// spec SCN-2.7: a scenario on a map the project compiled finds its BSP, as
// Play does: the one in the project's maps is put where the game reads maps, with the
// project's other files, before the game's files are looked for
#[test]
fn a_scenario_plays_a_map_the_project_compiled() {
    let root = dir("own-map");
    let mut loader = MemoryLoader::new();
    for (name, text) in [
        ("progs.src", "progs.dat\nworld.qc\n"),
        ("world.qc", &world()),
    ] {
        loader.insert(root.join(name), text.as_bytes().to_vec());
    }
    let mut workbench = Workbench::new(loader, Config::default());
    workbench.open_project(&root).unwrap();
    std::fs::create_dir_all(root.join("maps")).unwrap();
    std::fs::write(root.join("maps/room.bsp"), b"the project's own").unwrap();
    std::fs::create_dir_all(root.join("progs")).unwrap();
    std::fs::write(root.join("progs/thing.mdl"), b"a model").unwrap();
    let scenario = root.join("room.scenario");
    std::fs::write(&scenario, "map room\nframes 1\n").unwrap();
    // There is no game at /nowhere/game, so nothing is played; the map is in place by then.
    let error = preview()
        .run_scenario(&mut workbench, &scenario)
        .unwrap_err();
    assert!(matches!(error, ScenarioRunError::Preview(_)), "{error}");
    let placed: Vec<PathBuf> = std::fs::read_dir(root.join("build"))
        .unwrap()
        .filter_map(|entry| Some(entry.ok()?.path().join("maps/room.bsp")))
        .filter(|path| path.is_file())
        .collect();
    assert_eq!(placed.len(), 1, "{placed:?}");
    let placed = placed.first().unwrap();
    assert_eq!(std::fs::read(placed).unwrap(), b"the project's own");
    // And the project's other files a game reads, as Play places them.
    let model = placed.with_file_name("..").join("progs/thing.mdl");
    assert_eq!(std::fs::read(model).unwrap(), b"a model");

    // The BSP beside the open map of the scenario's name is the one played, wherever the
    // map is; one beside an open map of another name is not.
    let elsewhere = root.join("fresh");
    std::fs::create_dir_all(&elsewhere).unwrap();
    for name in ["arena", "other"] {
        std::fs::write(elsewhere.join(format!("{name}.bsp")), name).unwrap();
    }
    let arena = elsewhere.join("arena.map");
    std::fs::write(&arena, "{\n\"classname\" \"worldspawn\"\n}\n").unwrap();
    workbench
        .maps_mut()
        .open_map(&arena, qs_bsp::BspFormat::Quake)
        .unwrap();
    for (name, there) in [("arena", true), ("other", false)] {
        let scenario = root.join(format!("{name}.scenario"));
        std::fs::write(&scenario, format!("map {name}\nframes 1\n")).unwrap();
        assert!(preview().run_scenario(&mut workbench, &scenario).is_err());
        let played = placed.with_file_name(format!("{name}.bsp"));
        assert_eq!(played.is_file(), there, "{name}");
    }
}

/// A `worldspawn` that does nothing.
const EMPTY_WORLD: &str = "void() worldspawn = {};\n";

/// The program a project of `defs` and `world`, QuakeC holding its `worldspawn`, builds.
fn program_of(name: &str, defs: SystemDefs, world: &str) -> Vec<u8> {
    let root = dir(&format!("program-{name}"));
    std::fs::write(root.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    std::fs::write(
        root.join("world.qc"),
        format!("{}{world}", system_defs_of(defs)),
    )
    .unwrap();
    let mut workbench = Workbench::new(qc_project::FsLoader, Config::default());
    workbench.open_project(&root).unwrap();
    let built = workbench.build().unwrap();
    let output = &built.iter().find(|module| module.built).unwrap().output;
    std::fs::read(output).unwrap()
}

// spec SCN-2.9, QW-1.1, QW-1.2: a scenario plays as its module's game: QuakeWorld's reads
// qwprogs.dat with QuakeWorld's header CRC and starts QuakeWorld's server, and else progs.dat,
// which must still have that CRC; Quake's reads progs.dat alone
#[test]
fn a_scenario_plays_as_its_modules_game() {
    let game = dir("as-game");
    let id1 = game.join("id1");
    std::fs::create_dir_all(id1.join("maps")).unwrap();
    // The registered game, whose loose files in folders are read (FS-4.1, FS-4.2).
    std::fs::create_dir_all(id1.join("gfx")).unwrap();
    let pop: Vec<u8> = qs_vfs::FS_POP_TABLE
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect();
    std::fs::write(id1.join(qs_vfs::FS_POP_PATH), pop).unwrap();
    std::fs::write(id1.join("maps/room.bsp"), compiled_room().bsp).unwrap();
    std::fs::write(
        id1.join("qwprogs.dat"),
        program_of("qw", SystemDefs::QUAKE_WORLD, EMPTY_WORLD),
    )
    .unwrap();
    let words = ["-basedir".to_owned(), game.to_string_lossy().into_owned()];
    let scenario = Scenario::parse("map room\nframes 1\n").unwrap();
    // QuakeWorld's server took qwprogs.dat and the map, and checks its models as it starts
    // (QW-13.8), which only QuakeWorld's does.
    let error =
        super::play_on_game(&words, &scenario, GameProfile::own(Game::QuakeWorld)).unwrap_err();
    assert_eq!(
        error.to_string(),
        "QuakeWorld's server cannot start without progs/player.mdl"
    );
    let error = super::play_on_game(&words, &scenario, GameProfile::own(Game::Quake)).unwrap_err();
    assert_eq!(
        error.to_string(),
        "progs.dat is not on the game's search path"
    );
    std::fs::remove_file(id1.join("qwprogs.dat")).unwrap();
    std::fs::write(
        id1.join("progs.dat"),
        program_of("quake", SystemDefs::QUAKE, EMPTY_WORLD),
    )
    .unwrap();
    // Quake's server took progs.dat and ran a frame, which the empty program fails (no player
    // model precached), past every load.
    let error = super::play_on_game(&words, &scenario, GameProfile::own(Game::Quake)).unwrap_err();
    assert!(
        error.to_string().starts_with("a server frame failed: "),
        "{error}"
    );
    let error =
        super::play_on_game(&words, &scenario, GameProfile::own(Game::QuakeWorld)).unwrap_err();
    assert!(error.to_string().starts_with("progs.dat: "), "{error}");
}

// spec SCN-2.10, QW-15.1, QW-15.3: a QuakeWorld scenario reads QuakeWorld's search path, with the
// last -game folder as the gamedir the server's `gamedir` command sets, so the QuakeC sees its
// folder in the serverinfo's `*gamedir`, as Team Fortress checks it
#[test]
fn a_quakeworld_scenario_plays_in_its_gamedir() {
    let game = dir("qw-gamedir");
    let id1 = game.join("id1");
    std::fs::create_dir_all(id1.join("maps")).unwrap();
    std::fs::create_dir_all(id1.join("progs")).unwrap();
    std::fs::create_dir_all(id1.join("gfx")).unwrap();
    let pop: Vec<u8> = qs_vfs::FS_POP_TABLE
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect();
    std::fs::write(id1.join(qs_vfs::FS_POP_PATH), pop).unwrap();
    std::fs::write(id1.join("maps/room.bsp"), compiled_room().bsp).unwrap();
    // QW-13.8: the server takes a CRC of each checked model, whatever its bytes.
    for model in ["progs/player.mdl", "progs/eyes.mdl"] {
        std::fs::write(id1.join(model), b"model").unwrap();
    }
    let fortress = game.join("fortress");
    std::fs::create_dir_all(&fortress).unwrap();
    let world = "string(entity e, string key) infokey = #80;\n\
                 void(string e) error = #10;\n\
                 void() worldspawn = {\n\
                 if (infokey(world, \"*gamedir\") != \"fortress\") error(\"no gamedir\");\n\
                 };\n";
    std::fs::write(
        fortress.join("qwprogs.dat"),
        program_of("qw-gamedir", SystemDefs::QUAKE_WORLD, world),
    )
    .unwrap();
    let words = [
        "-basedir".to_owned(),
        game.to_string_lossy().into_owned(),
        "-game".to_owned(),
        "fortress".to_owned(),
    ];
    let scenario = Scenario::parse("map room\nframes 1\n").unwrap();
    let error =
        super::play_on_game(&words, &scenario, GameProfile::own(Game::QuakeWorld)).unwrap_err();
    // Past worldspawn: the empty program has no player to run a frame for.
    assert!(
        error.to_string().starts_with("a server frame failed: "),
        "{error}"
    );
}

// spec SCN-2.12: a scenario played as FTEQW reads FTE's search path, runs the program that the
// manifest names, and gives it the manifest's settings.
// spec FTEBI-23.2: a model that is not in the list is added, where id's server stops
#[test]
fn a_scenario_on_fteqw_starts_as_fte_does() {
    let game = dir("fte-start");
    let own = game.join("mine");
    std::fs::create_dir_all(own.join("maps")).unwrap();
    std::fs::write(own.join("maps/room.bsp"), compiled_room().bsp).unwrap();
    let manifest = "game mine\nbasegame mine\n-set sv_progs named\n-set chosen 7\n";
    std::fs::write(game.join("default.fmf"), manifest).unwrap();
    let world = "float(string name) cvar = #45;\n\
                 void(string e) error = #10;\n\
                 void() worldspawn = {\n\
                 if (cvar(\"chosen\") != 7) error(\"no setting\");\n\
                 };\n";
    std::fs::write(
        own.join("named.dat"),
        program_of("fte-start", SystemDefs::QUAKE, world),
    )
    .unwrap();
    let words = ["-basedir".to_owned(), game.to_string_lossy().into_owned()];
    let scenario = Scenario::parse("map room\nframes 1\n").unwrap();
    let profile = GameProfile::new(Game::Quake, Engine::Fteqw).unwrap();
    // The program precaches no model for its player, which FTE adds as the frame asks for it.
    let report = super::play_on_game(&words, &scenario, profile).unwrap();
    assert!(report.passed, "{:?}", report.error);
}

// spec SCN-2.13: a program reads a file of its game and writes over it. After each run the files are
// as they were, so a second run reads the same.
#[test]
fn a_scenario_leaves_the_files_of_its_game_as_they_were() {
    let game = dir("fte-files");
    let own = game.join("mine");
    std::fs::create_dir_all(own.join("maps")).unwrap();
    std::fs::create_dir_all(own.join("data")).unwrap();
    std::fs::write(own.join("maps/room.bsp"), compiled_room().bsp).unwrap();
    std::fs::write(own.join("data/old.txt"), b"before").unwrap();
    std::fs::write(game.join("default.fmf"), "game mine\nbasegame mine\n").unwrap();
    let world = "float(string name, float mode) fopen = #110;\n\
                 void(float file) fclose = #111;\n\
                 string(float file) fgets = #112;\n\
                 void(float file, string text) fputs = #113;\n\
                 void(string e) error = #10;\n\
                 float read, wrote;\n\
                 void(string name) write = {\n\
                 local float file; file = fopen(name, 2);\n\
                 if (file < 0) error(\"not written\");\n\
                 fputs(file, \"after\"); fclose(file);\n\
                 };\n\
                 void() worldspawn = {\n\
                 local float file; file = fopen(\"old.txt\", 0);\n\
                 if (file < 0) error(\"no file\");\n\
                 if (fgets(file) == \"before\") read = 1;\n\
                 fclose(file); write(\"old.txt\"); write(\"new.txt\");\n\
                 file = fopen(\"new.txt\", 0);\n\
                 if (fgets(file) == \"after\") wrote = 1;\n\
                 fclose(file);\n\
                 };\n";
    let program = program_of("fte-files", SystemDefs::QUAKE, world);
    std::fs::write(own.join("progs.dat"), program).unwrap();
    let words = ["-basedir".to_owned(), game.to_string_lossy().into_owned()];
    let expected = "map room\nframes 1\nexpect global read == 1\nexpect global wrote == 1\n";
    let scenario = Scenario::parse(expected).unwrap();
    let profile = GameProfile::new(Game::Quake, Engine::Fteqw).unwrap();
    for _ in 0..2 {
        let report = super::play_on_game(&words, &scenario, profile).unwrap();
        assert!(report.passed, "{report:?}");
        let old = std::fs::read(own.join("data/old.txt")).unwrap();
        assert_eq!(old, b"before");
        assert!(!own.join("data/new.txt").exists());
    }
}

// spec SCN-2.10, H2-8.7: a Hexen II scenario reads Hexen II's search path, which checks Raven's
// paks, not Quake's `gfx/pop.lmp`, and a search path that does not open says why in its words
#[test]
fn a_hexen2_scenario_reads_hexen2s_search_path() {
    let game = dir("h2-path");
    std::fs::create_dir_all(game.join("data1")).unwrap();
    std::fs::create_dir_all(game.join("mymod")).unwrap();
    let words = [
        "-basedir".to_owned(),
        game.to_string_lossy().into_owned(),
        "-game".to_owned(),
        "mymod".to_owned(),
    ];
    let scenario = Scenario::parse("map demo1\nframes 1\n").unwrap();
    let error = super::play_on_game(&words, &scenario, GameProfile::own(Game::Hexen2)).unwrap_err();
    assert_eq!(
        error.to_string(),
        "Unable to find a proper Hexen II installation"
    );
}

// spec SCN-2.10, QW-15.3: a QuakeWorld host's game directory is the last -game, its base
// directory the first -basedir, as the search path reads it; the other games have no gamedir
#[test]
fn a_hosts_words_are_read_as_the_search_path_reads_them() {
    let words: Vec<String> = [
        "-listen", "4", "-basedir", "/first", "-game", "ctf", "-basedir", "/second", "-game",
        "fortress", "+map", "start",
    ]
    .map(str::to_owned)
    .into();
    let world = super::GameWords::of(&words, GameProfile::own(Game::QuakeWorld));
    assert_eq!(world.gamedir, Some("fortress"));
    assert_eq!(world.basedir, "/first");
    // The host runs `gamedir` with it first, then QuakeWorld's warning setting, under the
    // first base directory.
    let options = world.options(Game::QuakeWorld);
    assert_eq!(options.startup, b"gamedir \"fortress\"\n\ncl_warncmd 1\n");
    assert_eq!(options.basedir, "/first");
    for game in [Game::Quake, Game::Hexen2] {
        let words = super::GameWords::of(&words, GameProfile::own(game));
        assert_eq!(words.gamedir, None);
        assert!(words.options(game).startup.is_empty());
    }
    let none = super::GameWords::of(&[], GameProfile::own(Game::QuakeWorld));
    assert_eq!((none.gamedir, none.basedir), (None, "."));
}

/// A `worldspawn` that does nothing after Quake's system definitions, which a program needs to
/// be played (PRJ-3.19).
fn world() -> String {
    format!("{}void() worldspawn = {{}};\n", system_defs())
}
