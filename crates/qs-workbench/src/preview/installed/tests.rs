// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use qc_progs::{Definitions, Engine, ProgsFile, Statement};
use qc_project::FsLoader;
use qs_commands::{CommandError, Precondition, Registry, Session};
use qs_engine::Flavour;
use qs_install::{Release, Title};
use qs_vfs::testing::pak_with_extra;
use qs_vfs::{FS_POP_PATH, FS_POP_TABLE};
use serde_json::{Value, json};

use super::{
    FolderKind, INSTALLED_GAMES, InstalledFolder, InstalledGame, InstalledPlay, PLAY_INSTALLED,
};
use crate::games::GameName;
use crate::preview::live_tests::{Context, Seen, Window};
use crate::preview::{
    BREAKPOINT, CONSOLE, PAUSE, PreviewConfig, PreviewError, RELOAD, STEP_BY, STOP,
};
use crate::{Config, PlayState, Preview, Workbench};

/// The launches an embedded host was asked for, and how many times it stopped.
type Counts = Rc<std::cell::RefCell<(Vec<qs_engine::LaunchSpec>, u32)>>;

/// A scratch folder, gone when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("qs-wb-installed-{name}-{}", std::process::id()));
        let _gone = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(std::fs::canonicalize(&dir).unwrap())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _gone = std::fs::remove_dir_all(&self.0);
    }
}

/// Writes each of `files`, a path under `root` and its bytes.
fn write(root: &Path, files: &[(&str, &[u8])]) {
    for (path, bytes) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}

/// A Quake install at `root`: the base game, the mission pack `hipnotic` and `mymod`, a mod
/// of loose files (FS-6.1, FS-6.8).
fn quake_install(root: &Path) {
    write(
        root,
        &[
            ("id1/pak0.pak", b"PACK"),
            ("hipnotic/pak0.pak", b"PACK"),
            ("mymod/progs.dat", b"not a program"),
            ("mymod/maps/mymap.bsp", b"not a map"),
        ],
    );
}

/// What a file was: its bytes and when it last changed.
type FileState = (Vec<u8>, std::time::SystemTime);

/// Every file and folder under `root`, by path, a file with its state.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, Option<FileState>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                found.insert(path.clone(), None);
                folders.push(path);
            } else {
                let changed = std::fs::metadata(&path).unwrap().modified().unwrap();
                found.insert(path.clone(), Some((std::fs::read(&path).unwrap(), changed)));
            }
        }
    }
    found
}

/// A session with no project open whose preview starts games in an embedded host, the
/// launches that host was asked for, and what each game it started was sent.
fn session() -> (Session<Context>, Counts, Rc<std::cell::RefCell<Vec<Seen>>>) {
    session_over(None)
}

/// [`session`] with `quake` the folder chosen for Quake.
fn session_over(
    quake: Option<PathBuf>,
) -> (Session<Context>, Counts, Rc<std::cell::RefCell<Vec<Seen>>>) {
    let counts: Counts = Rc::default();
    let seen = Rc::default();
    let window = Box::new(Window {
        shows: true,
        counts: Rc::clone(&counts),
        seen: Rc::clone(&seen),
    });
    let config = PreviewConfig {
        host: None,
        app: PathBuf::from("/nowhere/app"),
        game: quake,
        hexen2_game: None,
        extra: Vec::new(),
    };
    let mut registry = Registry::new();
    crate::register_preview(&mut registry).unwrap();
    let context = Context {
        workbench: Workbench::new(FsLoader, Config::default()),
        preview: Preview::with_embedded(config, window),
    };
    (Session::new(context, registry), counts, seen)
}

/// The words of a launch that name the game: `-basedir` and the folder, then `-game` and
/// the game folder.
fn game_words(spec: &qs_engine::LaunchSpec) -> Vec<String> {
    spec.game_words()
        .into_iter()
        .map(|word| word.to_string_lossy().into_owned())
        .collect()
}

/// The word after `--definition` in a launch's extra words.
fn definition(spec: &qs_engine::LaunchSpec) -> Option<&str> {
    let at = spec.extra.iter().position(|word| word == "--definition")?;
    spec.extra.get(at.checked_add(1)?).map(String::as_str)
}

/// The error `params` makes `game.play_installed` fail with, as it is said.
fn refused(session: &mut Session<Context>, params: Value) -> String {
    match session.execute(PLAY_INSTALLED, params) {
        Err(CommandError::Failed { error, .. }) => error.to_string(),
        other => panic!("{other:?}"),
    }
}

// No spec statement: L-247, PLAT-6: with no project open, game.play_installed is offered, and
// it starts the host with the install as its base directory and -game <mod>, the folder named
// in any case, writing nothing into the install
#[test]
fn an_installed_mod_plays_with_no_project_and_the_install_is_left_as_it_was() {
    let dir = Scratch::new("mod");
    let install = dir.0.join("Quake");
    quake_install(&install);
    let before = snapshot(&install);
    let (mut session, counts, _) = session();
    let info = session.registry().get(PLAY_INSTALLED).unwrap();
    assert_eq!(session.unmet_precondition(info), None);

    let status = session
        .execute(
            PLAY_INSTALLED,
            json!({ "install": install, "release": "original", "folder": "MyMod" }),
        )
        .unwrap();
    assert_eq!(status["state"], "playing");
    assert_eq!(status["status"], "Playing mymod on the Vanilla engine");
    {
        let counts = counts.borrow();
        let spec = &counts.0[0];
        assert_eq!(spec.run_root.path, install);
        assert_eq!(
            game_words(spec),
            ["-basedir", &install.to_string_lossy(), "-game", "mymod"]
        );
        assert_eq!(definition(spec), Some("quake"));
        assert_eq!(spec.map, None);
    }
    session.execute(STOP, json!({})).unwrap();
    assert_eq!(session.context().preview.state(), PlayState::Stopped);
    assert_eq!(snapshot(&install), before, "nothing in the install changed");
}

// No spec statement: L-247: the base game plays with no -game, on the map asked for, and an
// add-on with -game <add-on>; the first game is stopped before the second starts
#[test]
fn the_base_game_plays_alone_and_an_add_on_with_its_folder() {
    let dir = Scratch::new("base");
    let install = dir.0.join("Quake");
    quake_install(&install);
    let (mut session, counts, _) = session();
    let status = session
        .execute(
            PLAY_INSTALLED,
            json!({ "install": install, "release": "original", "map": "e1m1" }),
        )
        .unwrap();
    assert_eq!(status["status"], "Playing Quake on the Vanilla engine");
    session
        .execute(
            PLAY_INSTALLED,
            json!({ "install": install, "release": "original", "folder": "hipnotic" }),
        )
        .unwrap();
    let counts = counts.borrow();
    assert_eq!(
        game_words(&counts.0[0]),
        ["-basedir", &*install.to_string_lossy()]
    );
    assert_eq!(counts.0[0].map.as_deref(), Some("e1m1"));
    assert_eq!(
        game_words(&counts.0[1]),
        ["-basedir", &install.to_string_lossy(), "-game", "hipnotic"]
    );
    assert_eq!(
        counts.1, 1,
        "the first game stopped before the second started"
    );
}

// No spec statement: L-247, H2-8.8: Hexen II's mission pack plays with -portals, not -game,
// as Hexen II
#[test]
fn hexen2s_mission_pack_plays_with_portals() {
    let dir = Scratch::new("hexen2");
    let install = dir.0.join("Hexen II");
    write(
        &install,
        &[("data1/pak0.pak", b"PACK"), ("portals/pak3.pak", b"PACK")],
    );
    let (mut session, counts, _) = session();
    let status = session
        .execute(
            PLAY_INSTALLED,
            json!({ "install": install, "release": "hexen2", "folder": "portals" }),
        )
        .unwrap();
    assert_eq!(status["state"], "playing");
    let counts = counts.borrow();
    let spec = &counts.0[0];
    assert_eq!(game_words(spec), ["-basedir", &*install.to_string_lossy()]);
    assert!(
        spec.extra.iter().any(|word| word == "-portals"),
        "{:?}",
        spec.extra
    );
    assert_eq!(definition(spec), Some("hexen2"));
}

// No spec statement: L-247: a folder that is no game, a release the install lacks, a game
// folder it does not have and options that make no game are refused before anything starts,
// and said in the window
#[test]
fn what_the_install_does_not_hold_is_refused() {
    let dir = Scratch::new("refused");
    let install = dir.0.join("Quake");
    quake_install(&install);
    let (mut session, counts, _) = session();
    let empty = dir.0.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    assert_eq!(
        refused(
            &mut session,
            json!({ "install": empty, "release": "original" })
        ),
        format!("{}: no Quake game here", empty.display())
    );
    assert_eq!(
        refused(
            &mut session,
            json!({ "install": install, "release": "rerelease" })
        ),
        format!("{}: no Quake game here", install.display())
    );
    assert_eq!(
        refused(
            &mut session,
            json!({ "install": install, "release": "hexen2" })
        ),
        format!("{}: no Hexen II game here", install.display())
    );
    let said = refused(
        &mut session,
        json!({ "install": install, "release": "original", "folder": "rogue" }),
    );
    assert_eq!(
        said,
        format!("{}: no game folder rogue here", install.display())
    );
    let preview = &session.context().preview;
    assert_eq!(
        preview.status(),
        Some(format!("Play failed: {said}").as_str())
    );
    assert_eq!(preview.state(), PlayState::Stopped);
    let said = refused(
        &mut session,
        json!({ "install": install, "release": "original", "game": { "players": 0 } }),
    );
    assert!(said.contains('0'), "{said}");
    assert!(counts.borrow().0.is_empty(), "nothing started");
}

// No spec statement: L-247, UI-25: while an installed game runs, Reload and stepping a statement
// are refused with what they need, a breakpoint is kept for the project but not sent to the
// game, and Pause and the console work as in Play
#[test]
fn an_installed_game_has_no_source_to_reload_or_step() {
    let dir = Scratch::new("source");
    let install = dir.0.join("Quake");
    quake_install(&install);
    let (mut session, _, seen) = session();
    session
        .execute(
            PLAY_INSTALLED,
            json!({ "install": install, "release": "original" }),
        )
        .unwrap();
    for (id, params) in [
        (RELOAD, json!({})),
        (STEP_BY, json!({ "kind": "statement" })),
    ] {
        let error = session.execute(id, params).unwrap_err();
        assert!(
            matches!(
                error,
                CommandError::PreconditionUnmet {
                    precondition: Precondition::ProjectGame,
                    ..
                }
            ),
            "{id}: {error:?}"
        );
    }
    session
        .execute(BREAKPOINT, json!({ "file": "world.qc", "line": 3 }))
        .unwrap();
    session.execute(PAUSE, json!({})).unwrap();
    session
        .execute(CONSOLE, json!({ "command": "status" }))
        .unwrap();
    assert_eq!(session.context().preview.state(), PlayState::Paused);
    assert_eq!(session.context().preview.debugger().breakpoints().len(), 1);
    let methods: Vec<String> = seen.borrow()[0]
        .lock()
        .unwrap()
        .iter()
        .map(|(method, _)| method.clone())
        .collect();
    assert!(methods.contains(&"pause".to_owned()), "{methods:?}");
    assert!(methods.contains(&"console".to_owned()), "{methods:?}");
    assert!(
        !methods
            .iter()
            .any(|method| method.starts_with("breakpoint")),
        "{methods:?}"
    );
}

// No spec statement: L-247: an install's games are listed with its folder, its base directory
// and its game folders, the add-ons first and then the mods; a folder of a published add-on's
// name without its pak is a mod (FS-6.8)
#[test]
fn an_installs_games_list_their_add_ons_then_their_mods() {
    let dir = Scratch::new("list");
    let install = dir.0.join("Quake");
    quake_install(&install);
    write(
        &install,
        &[("rogue/progs.dat", b"loose files, not the pack")],
    );
    let found = Title::Quake.examine_folder(&install).unwrap();
    let folder = |name: &str, kind| InstalledFolder {
        name: name.to_owned(),
        kind,
    };
    assert_eq!(
        InstalledGame::of(&found),
        [InstalledGame {
            title: Title::Quake,
            release: Release::Original,
            install: install.clone(),
            base: install,
            folders: vec![
                folder("hipnotic", FolderKind::AddOn),
                folder("mymod", FolderKind::Mod),
                folder("rogue", FolderKind::Mod),
            ],
        }]
    );
}

// spec ENGT-6.8: an install offers the engines that play a game its folders may hold, by rules of
// their own, and no others
#[test]
fn an_installed_game_offers_the_engines_with_play_of_their_own() {
    let dir = Scratch::new("plays-on");
    let install = dir.0.join("Quake");
    quake_install(&install);
    let found = Title::Quake.examine_folder(&install).unwrap();
    let mut game = InstalledGame::of(&found).remove(0);
    let offered = |game: &InstalledGame| -> Vec<Engine> {
        Engine::ALL
            .into_iter()
            .filter(|&engine| game.offers(engine))
            .collect()
    };
    let quakes = [
        Engine::Vanilla,
        Engine::VkQuake,
        Engine::Fteqw,
        Engine::QuakeWorld,
    ];
    assert_eq!(offered(&game), quakes);
    game.release = Release::Rerelease;
    assert_eq!(offered(&game), quakes);
    game.release = Release::Hexen2;
    assert_eq!(offered(&game), [Engine::Fteqw, Engine::Hexen2]);
}

// No spec statement: L-247, PRJ-3.14, PLAT-8: game.installed lists the install chosen for Play,
// a folder no store put there, once, however its folder is spelled
#[test]
fn the_install_chosen_for_play_is_listed_once() {
    let dir = Scratch::new("chosen");
    let install = dir.0.join("Quake");
    quake_install(&install);
    let (mut session, _, _) = session_over(Some(install.clone()));
    let listed = session.execute(INSTALLED_GAMES, json!({})).unwrap();
    let chosen: Vec<&Value> = listed
        .as_array()
        .unwrap()
        .iter()
        .filter(|game| game["install"] == json!(install))
        .collect();
    assert_eq!(chosen.len(), 1, "{listed}");
    assert_eq!(chosen[0]["release"], "original");
    assert_eq!(chosen[0]["folders"][0]["name"], "hipnotic");
    let found = Title::Quake.examine_folder(&install).unwrap();
    let mut spelled = found.clone();
    spelled.root = install.join("id1").join("..");
    assert_eq!(
        InstalledGame::listed([found, spelled]),
        InstalledGame::of(&Title::Quake.examine_folder(&install).unwrap())
    );
}

/// A preview that starts games in an embedded host, with no project, and the launches it asked
/// for.
fn preview() -> (Preview, Counts) {
    let counts: Counts = Rc::default();
    let window = Box::new(Window {
        shows: true,
        counts: Rc::clone(&counts),
        seen: Rc::default(),
    });
    let config = PreviewConfig {
        host: None,
        app: PathBuf::from("/nowhere/app"),
        game: None,
        hexen2_game: None,
        extra: Vec::new(),
    };
    (Preview::with_embedded(config, window), counts)
}

/// What to play from the install at `install`.
fn installed(
    install: &Path,
    release: Release,
    folder: Option<&str>,
    map: Option<&str>,
) -> InstalledPlay {
    InstalledPlay {
        install: install.to_path_buf(),
        release,
        folder: folder.map(str::to_owned),
        map: map.map(str::to_owned),
        engine: None,
    }
}

// No spec statement: L-247, PRJ-3.14, P5-07: an installed game is not the project's: the
// project still reads its own game's data, the map editor's edits are not sent to it, and a
// reload held back for an earlier game is dropped
#[test]
fn an_installed_game_is_not_taken_for_the_projects() {
    let dir = Scratch::new("not-project");
    let install = dir.0.join("Hexen II");
    write(&install, &[("data1/pak0.pak", b"PACK")]);
    let (mut preview, _) = preview();
    preview.would_reset = vec!["field health: reset".to_owned()];
    preview.flavour = Flavour::Hexen2;
    preview
        .play_installed(
            &installed(&install, Release::Hexen2, None, Some("demo1")),
            crate::GameOptions::default(),
        )
        .unwrap();
    assert!(preview.would_reset().is_empty());
    assert_eq!(preview.title(GameName::Quake), Title::Quake);
    preview.live.as_mut().unwrap().map = Some("demo1".to_owned());
    assert!(!preview.plays_in_step(Path::new("maps/demo1.map")));
    preview.live.as_mut().unwrap().played = super::Played::Project;
    assert!(preview.plays_in_step(Path::new("maps/demo1.map")));
}

// No spec statement: L-247, L-228: the map is named as Play names it, a path under maps with its
// extension taken as the name, and a blank one is none
#[test]
fn the_map_is_named_as_play_names_it() {
    let dir = Scratch::new("map-name");
    let install = dir.0.join("Quake");
    quake_install(&install);
    let (mut preview, counts) = preview();
    for map in ["maps/e1m1.bsp", " e1m1 ", "   "] {
        preview
            .play_installed(
                &installed(&install, Release::Original, None, Some(map)),
                crate::GameOptions::default(),
            )
            .unwrap();
    }
    let maps: Vec<Option<String>> = counts
        .borrow()
        .0
        .iter()
        .map(|spec| spec.map.clone())
        .collect();
    assert_eq!(
        maps,
        [Some("e1m1".to_owned()), Some("e1m1".to_owned()), None]
    );
}

// No spec statement: L-247, H2-8.9, H2-9.1: HexenWorld's hw, which Hexen II's -game adds nothing for, is
// neither listed nor played
#[test]
fn hexenworlds_folder_is_not_offered() {
    let dir = Scratch::new("hw");
    let install = dir.0.join("Hexen II");
    write(
        &install,
        &[
            ("data1/pak0.pak", b"PACK"),
            ("HW/pak4.pak", b"PACK"),
            ("mymod/pak0.pak", b"PACK"),
        ],
    );
    let found = Title::Hexen2.examine_folder(&install).unwrap();
    let names: Vec<String> = InstalledGame::of(&found)[0]
        .folders
        .iter()
        .map(|folder| folder.name.clone())
        .collect();
    assert_eq!(names, ["mymod"]);
    let (mut preview, counts) = preview();
    let error = preview
        .play_installed(
            &installed(&install, Release::Hexen2, Some("hw"), None),
            crate::GameOptions::default(),
        )
        .unwrap_err();
    assert!(
        matches!(error, PreviewError::NoGameFolder { .. }),
        "{error}"
    );
    assert!(counts.borrow().0.is_empty());
}

/// A program of `game`'s with one statement of the opcode `op`.
fn program(game: Definitions, op: u32) -> Vec<u8> {
    qc_progs::write(&ProgsFile {
        crc: game.header_crc(),
        statements: vec![Statement {
            op,
            ..Statement::default()
        }],
        ..ProgsFile::default()
    })
    .unwrap()
}

/// FTE's first opcode past id's (ENGT-6.3).
const FTE_OPCODE: u32 = 66;

/// A Quake install at `root` with the game folder `mymod`, whose `file` is `program`.
fn install_with(root: &Path, file: &str, program: &[u8]) {
    // FS-4.2: the table that makes the game registered, which a `-game` needs.
    let pop: Vec<u8> = FS_POP_TABLE
        .into_iter()
        .flat_map(u16::to_be_bytes)
        .collect();
    let id1 = pak_with_extra(
        &[
            (b"progs.dat".as_slice(), b"id's".as_slice()),
            (FS_POP_PATH.as_bytes(), pop.as_slice()),
        ],
        &[],
    );
    let file = format!("mymod/{file}");
    // FS-6.1: a maps folder makes a folder with `qwprogs.dat` alone a game directory.
    write(
        root,
        &[
            ("id1/pak0.pak", &id1),
            (&file, program),
            ("mymod/maps/mymap.bsp", b"not a map"),
        ],
    );
}

/// The words of a launch after `--definition` and `--engine`.
fn played(spec: &qs_engine::LaunchSpec) -> (Option<&str>, Option<&str>) {
    let at = spec.extra.iter().position(|word| word == "--engine");
    let engine = at.and_then(|at| spec.extra.get(at.checked_add(1)?));
    (definition(spec), engine.map(String::as_str))
}

// spec ENGT-6.1, ENGT-6.3, ENGT-6.5, ENGT-6.9: with no engine named, a mod plays as the game its
// program's CRC names, wherever FTEQW finds the program: on FTEQW with FTE's opcodes, and with
// id's alone on that game's own engine; the status names the engine
#[test]
fn an_installed_mod_plays_on_the_engine_it_was_made_for() {
    let quake = Definitions::Quake;
    let quake_world = Definitions::QuakeWorld;
    for (name, file, program, expected, status) in [
        (
            "fte-quake",
            "progs.dat",
            program(quake, FTE_OPCODE),
            ("quake", "fteqw"),
            "Playing mymod on the FTEQW engine",
        ),
        (
            "fte-qw",
            "qwprogs.dat",
            program(quake_world, FTE_OPCODE),
            ("quakeworld", "fteqw"),
            "Playing mymod on the FTEQW engine",
        ),
        (
            "ids",
            "progs.dat",
            program(quake, 0),
            ("quake", "vanilla"),
            "Playing mymod on the Vanilla engine",
        ),
        (
            "ids-qw",
            "qwprogs.dat",
            program(quake_world, 0),
            ("quakeworld", "quakeworld"),
            "Playing mymod on the QuakeWorld engine",
        ),
    ] {
        let dir = Scratch::new(name);
        let install = dir.0.join("Quake");
        install_with(&install, file, &program);
        let (mut session, counts, _) = session();
        let answer = session
            .execute(
                PLAY_INSTALLED,
                json!({ "install": install, "release": "original", "folder": "mymod" }),
            )
            .unwrap();
        assert_eq!(answer["status"], status);
        let (game, engine) = expected;
        assert_eq!(played(&counts.borrow().0[0]), (Some(game), Some(engine)));
    }
}

// spec ENGT-6.5, ENGT-6.9: a folder with a program for each game plays the one that the engine
// named loads, and Quake's with no engine named
#[test]
fn an_engine_named_plays_its_own_program_of_two() {
    let dir = Scratch::new("two-programs");
    let install = dir.0.join("Quake");
    install_with(&install, "progs.dat", &program(Definitions::Quake, 0));
    let quake_world = program(Definitions::QuakeWorld, 0);
    write(&install, &[("mymod/qwprogs.dat", &quake_world)]);
    let (mut session, counts, _) = session();
    for (engine, expected) in [
        (Value::Null, ("quake", "vanilla")),
        (json!("quakeworld"), ("quakeworld", "quakeworld")),
        (json!("fteqw"), ("quake", "fteqw")),
    ] {
        let play = json!({
            "install": install, "release": "original", "folder": "mymod", "engine": engine,
        });
        session.execute(PLAY_INSTALLED, play).unwrap();
        let counts = counts.borrow();
        let (game, engine) = expected;
        assert_eq!(played(counts.0.last().unwrap()), (Some(game), Some(engine)));
    }
}

// spec ENGT-6.5: an engine named is used in place of the one found, as the game the program's CRC
// names when it plays that; one that plays neither is refused, and a game running goes on
#[test]
fn an_engine_named_is_used_in_place_of_the_one_found() {
    let dir = Scratch::new("named");
    let install = dir.0.join("Quake");
    install_with(
        &install,
        "progs.dat",
        &program(Definitions::QuakeWorld, FTE_OPCODE),
    );
    let (mut session, counts, _) = session();
    let play = |engine: &str| {
        json!({
            "install": install, "release": "original", "folder": "mymod", "engine": engine,
        })
    };
    for (engine, game) in [
        ("vanilla", "quake"),
        ("vkquake", "quake"),
        ("fteqw", "quakeworld"),
        ("quakeworld", "quakeworld"),
    ] {
        session.execute(PLAY_INSTALLED, play(engine)).unwrap();
        let counts = counts.borrow();
        let last = counts.0.last().unwrap();
        assert_eq!(played(last), (Some(game), Some(engine)));
    }
    assert_eq!(
        refused(&mut session, play("hexen2")),
        "the Hexen II engine does not play Quake"
    );
    assert_eq!(counts.borrow().0.len(), 4);
    assert!(session.context().preview.live.is_some());
}
