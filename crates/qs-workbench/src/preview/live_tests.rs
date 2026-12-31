// SPDX-License-Identifier: GPL-3.0-or-later

//! The map editor's edits reaching a running game (P5-07, MAP-12): the preview sends each
//! change of the open map's entities over the bridge, to a host that records what it is sent.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::io::{BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use interprocess::local_socket::traits::Listener as _;
use interprocess::local_socket::{GenericFilePath, ListenerOptions, ToFsName as _};
use qc_project::FsLoader;
use qs_bridge::{
    Answer, Capabilities, ErrorCode, Host, HostInfo, Id, Message, RpcError,
    Session as BridgeSession, read_frame, write_frame,
};
use qs_commands::{Registry, Session};
use qs_engine::{Client, Running};
use qs_map_light::Sidecars;
use serde_json::{Value, json};

use crate::map::compile::tests::Context as MapContext;
use crate::map::full_build::tests::{Scratch, compiled_room};
use crate::preview::engine::{
    GAME_ACT, GAME_CHECKPOINT, GAME_FIND_EXIT, GAME_GOTO, GAME_RESTORE, GAME_STATE, register_engine,
};
use crate::preview::{HasPreview, PreviewConfig, PreviewError};
use crate::vm_run::tests::{system_defs, system_defs_of};
use crate::{Config, HasWorkbench, PlayState, Preview, Workbench};
use qc_edict::system::SystemDefs;
use qs_map_edit::{MAP_DUPLICATE, MAP_MOVE, MAP_OPEN, MAP_PLACE, register_map_edit};

/// The world, a monster and a light.
const MAP: &str = "{\n\"classname\" \"worldspawn\"\n}\n\
    {\n\"classname\" \"monster_army\"\n\"origin\" \"0 0 24\"\n\"angle\" \"90\"\n}\n\
    {\n\"classname\" \"light\"\n\"origin\" \"0 0 64\"\n}\n";

/// The word in a BSP's path that makes [`Recording`] refuse to swap it in.
const STOPPED: &str = "stopped-in-frame";

/// A host that records each request it is sent and answers `entity/spawn` with edict 9; it
/// refuses a `map/swap` of a BSP under a folder named for [`STOPPED`], as the host refuses
/// one while a frame is stopped at a statement (BRIDGE-4.14).
struct Recording(Seen);

impl Host for Recording {
    fn info(&self) -> HostInfo {
        HostInfo {
            name: "recording".to_owned(),
            version: "0".to_owned(),
            engine: "test".to_owned(),
        }
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::of([
            "entity/spawn",
            "entity/edit",
            "entity/remove",
            "map/swap",
            "player/spawn_at",
            "pause",
            "resume",
            "step",
            "console",
            "input",
            "advance",
            "state",
            "checkpoint",
            "restore",
            "goto",
            "find_exit",
        ])
    }

    fn call(&mut self, _id: &Id, method: &str, params: &Value) -> Answer {
        self.0
            .lock()
            .unwrap()
            .push((method.to_owned(), params.clone()));
        if method == "map/swap"
            && params["bsp"]
                .as_str()
                .is_some_and(|path| path.contains(STOPPED))
        {
            return Answer::Now(Err(RpcError::new(
                ErrorCode::StoppedInFrame,
                "a frame is stopped at a statement; step or resume to its end first",
            )));
        }
        Answer::Now(Ok(match method {
            "entity/spawn" => json!({ "edict": 9 }),
            "advance" | "goto" | "find_exit" => json!({
                "frames": params["frames"],
                "end": "done",
                "time": 1.5,
                "state": { "level": null, "player": "no_level" },
            }),
            "state" | "restore" => json!({ "level": null, "player": "no_level" }),
            "input" => json!({ "time": 1.5 }),
            "checkpoint" => json!({ "name": params["name"], "map": "start", "time": 1.5 }),
            _ => json!({}),
        }))
    }

    fn shutdown(&mut self) {}
}

/// The requests a [`Recording`] host was sent, each its method and parameters.
pub(super) type Seen = std::sync::Arc<std::sync::Mutex<Vec<(String, Value)>>>;

/// A client of a [`Recording`] host, and what it records.
fn recording_client() -> (Client, Seen) {
    static SOCKETS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let name = format!(
        "qs-workbench-live-{}-{}",
        std::process::id(),
        SOCKETS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let path = if cfg!(windows) {
        PathBuf::from(format!(r"\\.\pipe\{name}"))
    } else {
        std::env::temp_dir().join(format!("{name}.sock"))
    };
    let listener = ListenerOptions::new()
        .name(path.as_os_str().to_fs_name::<GenericFilePath>().unwrap())
        .try_overwrite(true)
        .create_sync()
        .unwrap();
    let seen = std::sync::Arc::default();
    let mut host = Recording(std::sync::Arc::clone(&seen));
    std::thread::spawn(move || {
        let stream = listener.accept().unwrap();
        let mut reader = BufReader::new(&stream);
        let mut session = BridgeSession::new();
        while let Ok(Some(content)) = read_frame(&mut reader) {
            let Ok(message) = Message::parse(&content) else {
                return;
            };
            if let Some(response) = session.handle(&mut host, message).response {
                let mut out = &stream;
                write_frame(&mut out, &response.to_bytes()).unwrap();
                out.flush().unwrap();
            }
        }
    });
    let mut client = Client::connect(&path, 100, Duration::from_millis(10)).unwrap();
    client.initialize("tests").unwrap();
    (client, seen)
}

/// A workbench and a preview whose game plays the map `test`.
pub(super) struct Context {
    pub(super) workbench: Workbench<FsLoader>,
    pub(super) preview: Preview,
}

impl qs_commands::Preconditions for Context {
    fn is_met(&self, precondition: qs_commands::Precondition) -> bool {
        self.workbench.is_met(precondition) || self.preview.is_met(precondition)
    }
}

impl crate::HasMap for Context {
    type Project = Workbench<FsLoader>;
    type Live = Preview;

    fn map_store(&mut self) -> &mut crate::MapStore {
        self.workbench.maps_mut()
    }

    fn map_project(&mut self) -> &mut Workbench<FsLoader> {
        &mut self.workbench
    }

    fn live_map(&mut self) -> Option<&mut Preview> {
        Some(&mut self.preview)
    }
}

impl HasWorkbench for Context {
    type Loader = FsLoader;

    fn workbench(&mut self) -> &mut Workbench<FsLoader> {
        &mut self.workbench
    }
}

impl HasPreview for Context {
    fn workbench_and_preview(&mut self) -> (&mut Workbench<FsLoader>, &mut Preview) {
        (&mut self.workbench, &mut self.preview)
    }
}

// No spec statement: P5-07, MAP-12: placing a monster in the map editor spawns it in the game
// playing the map, at its place; an undo removes it, a move edits it, and a map the game is not
// on sends nothing
/// A session whose game plays the map `test`, having loaded entities of `classnames`; the
/// directory holding `test.map` and `other.map`, both [`MAP`], and what the game was sent.
fn playing(name: &str, classnames: &[&str]) -> (PathBuf, Session<Context>, Seen) {
    let dir = std::env::temp_dir().join(format!("qs-wb-live-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("test.map"), MAP).unwrap();
    std::fs::write(dir.join("other.map"), MAP).unwrap();
    let (client, seen) = recording_client();
    // The host's process stands in for the game's; the test binary listing its tests exits.
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--list")
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let preview = Preview::playing(Running { child, client }, "TEST", classnames);
    let mut registry = Registry::new();
    register_map_edit(&mut registry).unwrap();
    let context = Context {
        workbench: Workbench::new(FsLoader, Config::default()),
        preview,
    };
    (dir, Session::new(context, registry), seen)
}

/// The classnames of [`MAP`]'s entities.
const LOADED: [&str; 3] = ["worldspawn", "monster_army", "light"];

#[test]
fn placing_a_monster_spawns_it_in_the_running_game() {
    let (dir, mut session, seen) = playing("place", &LOADED);
    let other = dir.join("other.map");
    session
        .execute(MAP_OPEN, json!({ "path": dir.join("test.map") }))
        .unwrap();
    session
        .execute(
            MAP_PLACE,
            json!({ "classname": "monster_dog", "origin": [8.0, 0.0, 24.0], "keys": [] }),
        )
        .unwrap();
    session
        .execute(MAP_MOVE, json!({ "entity": 3, "by": [16.0, 0.0, 0.0] }))
        .unwrap();
    session.undo().unwrap();
    session.undo().unwrap();
    let sent = std::mem::take(&mut *seen.lock().unwrap());
    let methods: Vec<&str> = sent.iter().map(|(method, _)| method.as_str()).collect();
    assert_eq!(
        methods,
        [
            "entity/spawn",
            "entity/edit",
            "entity/edit",
            "entity/remove"
        ]
    );
    assert_eq!(
        sent[0].1,
        json!({
            "classname": "monster_dog",
            "keyvalues": [{ "key": "origin", "value": "8 0 24" }],
            "map_entity": 3,
        })
    );
    assert_eq!(
        sent[1].1,
        json!({ "map_entity": 3, "keyvalues": [{ "key": "origin", "value": "24 0 24" }] })
    );
    assert_eq!(sent[3].1, json!({ "map_entity": 3 }));

    session.execute(MAP_OPEN, json!({ "path": other })).unwrap();
    session
        .execute(MAP_MOVE, json!({ "entity": 1, "by": [1.0, 0.0, 0.0] }))
        .unwrap();
    assert!(seen.lock().unwrap().is_empty(), "the game is not on other");
}

// No spec statement: P5-07, BRIDGE-4.13: a map whose entities are not the ones the game loaded
// sends nothing, said once; a brush entity placed needs a compile and stops the changes after
// it
#[test]
fn a_map_out_of_step_sends_nothing() {
    let (dir, mut session, seen) = playing("apart", &["worldspawn"]);
    session
        .execute(MAP_OPEN, json!({ "path": dir.join("test.map") }))
        .unwrap();
    for _ in 0..2 {
        session
            .execute(MAP_MOVE, json!({ "entity": 1, "by": [8.0, 0.0, 0.0] }))
            .unwrap();
    }
    assert!(seen.lock().unwrap().is_empty());
    let notes: Vec<String> = session
        .context()
        .preview
        .console()
        .map(|line| line.text.clone())
        .collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("next compile"), "{notes:?}");

    let mut loaded = LOADED.to_vec();
    loaded.push("func_door");
    let (dir, mut session, seen) = playing("brush", &loaded);
    let map = dir.join("test.map");
    let door =
        "{\n\"classname\" \"func_door\"\n{\n( 0 0 0 ) ( 0 1 0 ) ( 1 0 0 ) door 0 0 0 1 1\n}\n}\n";
    std::fs::write(&map, format!("{MAP}{door}")).unwrap();
    session.execute(MAP_OPEN, json!({ "path": map })).unwrap();
    session
        .execute(MAP_DUPLICATE, json!({ "entity": 3 }))
        .unwrap();
    session
        .execute(MAP_MOVE, json!({ "entity": 1, "by": [8.0, 0.0, 0.0] }))
        .unwrap();
    assert!(seen.lock().unwrap().is_empty(), "the copy needs a compile");
    let notes: Vec<String> = session
        .context()
        .preview
        .console()
        .map(|line| line.text.clone())
        .collect();
    assert!(
        notes.iter().any(|n| n.contains("brush entity")),
        "{notes:?}"
    );
}

/// A preview whose game plays the map `test`, on a host that records what it is sent.
fn playing_test() -> (Preview, Seen) {
    let (client, seen) = recording_client();
    // The host's process stands in for the game's; the test binary listing its tests exits.
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--list")
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    (
        Preview::playing(Running { child, client }, "TEST", &LOADED),
        seen,
    )
}

/// The fast compile's BSP and portals of the room the full compile builds.
fn room_inputs() -> (
    Vec<u8>,
    Vec<u8>,
    Sidecars,
    Option<Vec<u8>>,
    qs_bsp::BspFormat,
) {
    let compiled = compiled_room();
    (
        compiled.bsp,
        compiled.portal_file.unwrap(),
        Sidecars::new(compiled.surfaces, compiled.leaves),
        None,
        qs_bsp::BspFormat::Quake,
    )
}

// spec BRIDGE-4.18: a full compile, once done, is swapped into the game on its map from the file
// it was written to, each brush entity named by its place and its model, then put where the
// played BSP is; one for a map the game is not on is dropped
#[test]
fn a_full_build_is_swapped_into_the_running_game() {
    let dir = Scratch::new("full-swap");
    let target = dir.0.join("test.bsp");
    std::fs::write(&target, b"the fast compile").unwrap();
    let (preview, seen) = &mut playing_test();
    preview.start_full_build("test".to_owned(), target.clone(), room_inputs());
    preview.wait_for_full_build();
    let sent = std::mem::take(&mut *seen.lock().unwrap());
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].0, "map/swap");
    let side = dir.0.join("test.full.bsp");
    assert_eq!(
        sent[0].1,
        json!({
            "bsp": side.to_string_lossy(),
            "models": [{ "map_entity": 3, "model": "*1" }],
        })
    );
    assert!(!side.exists(), "put in place");
    assert_ne!(std::fs::read(&target).unwrap(), b"the fast compile");
    assert!(
        preview
            .console()
            .any(|line| line.text.contains("The full compile is in")),
        "said in the console"
    );

    preview.start_full_build("other".to_owned(), dir.0.join("other.bsp"), room_inputs());
    preview.wait_for_full_build();
    assert!(
        seen.lock().unwrap().is_empty(),
        "the game is not on that map"
    );
    assert!(
        !dir.0.join("other.full.bsp").exists(),
        "its file taken away"
    );
}

// spec BRIDGE-4.14: a full compile the host refuses while the game is stopped at a statement is
// kept for another try, and the game plays on: the refusal is an answer, not a closed host; while
// the debugger knows the game is stopped it is not tried
#[test]
fn a_full_build_refused_while_stopped_in_a_frame_is_kept() {
    let dir = Scratch::new(STOPPED);
    let target = dir.0.join("test.bsp");
    std::fs::write(&target, b"the fast compile").unwrap();
    let (preview, seen) = &mut playing_test();
    preview.start_full_build("test".to_owned(), target.clone(), room_inputs());
    preview.wait_for_full_build();
    let sent = std::mem::take(&mut *seen.lock().unwrap());
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].0, "map/swap");
    preview.poll();
    assert_eq!(preview.state(), crate::PlayState::Playing);
    assert_ne!(preview.status(), Some("The game closed"));
    assert!(preview.full_build.is_some(), "kept for another try");
    assert!(dir.0.join("test.full.bsp").exists());
    assert_eq!(std::fs::read(&target).unwrap(), b"the fast compile");
    assert!(
        !preview
            .console()
            .any(|line| line.text.contains("not swapped in")),
        "nothing to say yet"
    );
    // Each poll tries again, the one above and this one.
    preview.poll();
    let sent = std::mem::take(&mut *seen.lock().unwrap());
    let methods: Vec<&str> = sent.iter().map(|(method, _)| method.as_str()).collect();
    assert_eq!(methods, ["map/swap", "map/swap"]);
    assert!(preview.full_build.is_some());
    // Stopped at a breakpoint, a poll sends nothing until the game goes on.
    preview.take_event(
        "state/changed",
        &json!({ "state": "paused", "reason": "breakpoint",
        "location": { "function": "f", "file": "a.qc", "line": 1 } }),
    );
    preview.poll();
    let sent = std::mem::take(&mut *seen.lock().unwrap());
    assert!(
        sent.iter().all(|(method, _)| method != "map/swap"),
        "no swap while stopped: {sent:?}"
    );
    assert!(preview.full_build.is_some());
}

// No spec statement: P7-02: a full compile is not swapped in when the map's entities were edited
// in the game while it ran, which moves their places, nor when another compile was written over
// the played BSP; the first is said in the console
#[test]
fn a_stale_full_build_is_dropped() {
    let dir = Scratch::new("full-stale");
    let target = dir.0.join("test.bsp");
    std::fs::write(&target, b"the fast compile").unwrap();
    let (preview, recorded) = &mut playing_test();
    preview.start_full_build("test".to_owned(), target.clone(), room_inputs());
    // An edit reaches the game while the build runs.
    let before = qs_map::MapFile::parse(MAP.as_bytes()).unwrap().entities;
    preview.send_map_changes(
        &dir.0.join("test.map"),
        &before,
        &[qs_map_edit::LiveChange::Remove {
            place: qs_map_edit::EntityIndex::new(2),
        }],
    );
    recorded.lock().unwrap().clear();
    preview.wait_for_full_build();
    assert!(recorded.lock().unwrap().is_empty(), "not swapped in");
    assert!(
        preview
            .console()
            .any(|line| line.text.contains("changed in the game")),
        "said in the console"
    );

    preview.start_full_build("test".to_owned(), target.clone(), room_inputs());
    std::fs::write(&target, b"another compile").unwrap();
    preview.wait_for_full_build();
    assert!(
        recorded.lock().unwrap().is_empty(),
        "not swapped over the newer compile"
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"another compile");
}

// No spec statement: P7-02: one full compile runs at a time: one asked for while another runs
// starts when it is done, the other's result dropped
#[test]
fn a_full_build_asked_for_while_one_runs_replaces_it() {
    let dir = Scratch::new("full-queue");
    let target = dir.0.join("test.bsp");
    std::fs::write(&target, b"the fast compile").unwrap();
    let (preview, seen) = &mut playing_test();
    preview.start_full_build("test".to_owned(), dir.0.join("first.bsp"), room_inputs());
    preview.start_full_build("test".to_owned(), target, room_inputs());
    preview.wait_for_full_build();
    let sent = std::mem::take(&mut *seen.lock().unwrap());
    assert_eq!(sent.len(), 1, "only the last is swapped in: {sent:?}");
    assert_eq!(
        sent[0].1["bsp"],
        json!(dir.0.join("test.full.bsp").to_string_lossy())
    );
    assert!(
        !dir.0.join("first.full.bsp").exists(),
        "the first's file taken away"
    );
}

/// An embedded host that hands out a [`Recording`] host's client, and counts: the specs it
/// started, how many times it stopped, and what each host it started was sent.
pub(super) struct Window {
    pub(super) shows: bool,
    pub(super) counts: std::rc::Rc<std::cell::RefCell<(Vec<qs_engine::LaunchSpec>, u32)>>,
    pub(super) seen: std::rc::Rc<std::cell::RefCell<Vec<Seen>>>,
}

impl qs_engine::EmbeddedHost for Window {
    fn shows(&self) -> bool {
        self.shows
    }

    fn start(
        &mut self,
        spec: &qs_engine::LaunchSpec,
        _client_name: &str,
    ) -> Result<Client, qs_engine::LaunchError> {
        self.counts.borrow_mut().0.push(spec.clone());
        let (client, seen) = recording_client();
        self.seen.borrow_mut().push(seen);
        Ok(client)
    }

    fn stop(&mut self) {
        let mut counts = self.counts.borrow_mut();
        counts.1 = counts.1.saturating_add(1);
    }
}

// No spec statement: ENG-10, ADR-0028: a Play starts the game through the app's embedded host
// when it shows the game, with no host program and no window to place, and Stop stops it there;
// when it does not, the preview host's process is asked for as before
#[test]
fn a_play_starts_the_game_in_the_apps_own_window_when_it_shows_it() {
    use crate::preview::{GameStart, PlayState};
    let dir = std::env::temp_dir().join(format!("qs-wb-embedded-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&dir);
    let project = dir.join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    std::fs::write(project.join("world.qc"), world()).unwrap();
    // A folder holding id1/pak0.pak is a game (FS-6.1).
    let game = dir.join("game");
    std::fs::create_dir_all(game.join("id1")).unwrap();
    std::fs::write(game.join("id1/pak0.pak"), b"PACK").unwrap();
    let config = || PreviewConfig {
        host: Some(dir.join("no-host")),
        app: PathBuf::from("/nowhere/app"),
        game: Some(game.clone()),
        hexen2_game: None,
        extra: vec!["--nosound".to_owned()],
    };
    let mut workbench = Workbench::new(FsLoader, Config::default());
    workbench.open_project(&project).unwrap();

    let counts = std::rc::Rc::default();
    let window = |shows| {
        Box::new(Window {
            shows,
            counts: std::rc::Rc::clone(&counts),
            seen: std::rc::Rc::default(),
        })
    };
    let mut hidden = Preview::with_embedded(config(), window(false));
    let error = hidden
        .play(&mut workbench, None, crate::GameOptions::default())
        .unwrap_err();
    assert!(matches!(error, PreviewError::Launch(_)), "{error}");
    assert!(counts.borrow().0.is_empty(), "the window was not asked");

    let mut shown = Preview::with_embedded(config(), window(true));
    shown
        .play(
            &mut workbench,
            Some("start".to_owned()),
            crate::GameOptions::default(),
        )
        .unwrap();
    assert_eq!(shown.state(), PlayState::Playing);
    assert!(shown.is_embedded());
    {
        let counts = counts.borrow();
        let spec = &counts.0[0];
        assert_eq!(spec.map.as_deref(), Some("start"));
        assert_eq!(
            spec.extra,
            ["--nosound", "--definition", "quake", "--engine", "vanilla"]
        );
        assert_eq!(spec.host, PathBuf::new(), "no host program is looked for");
    }
    shown.stop();
    assert_eq!(shown.state(), PlayState::Stopped);
    assert!(!shown.is_embedded());
    assert_eq!(counts.borrow().1, 1, "the window stopped its game");
    // spec BRIDGE-3.6: a game asked for paused is launched with `--paused` and is paused
    // from the start
    let built = workbench.built_program().unwrap();
    shown
        .play_built(
            built,
            Some("start".to_owned()),
            GameStart::Paused,
            crate::GameOptions::default(),
        )
        .unwrap();
    assert_eq!(shown.state(), PlayState::Paused);
    assert_eq!(
        counts.borrow().0[1].extra,
        [
            "--nosound",
            "--definition",
            "quake",
            "--engine",
            "vanilla",
            "--paused"
        ]
    );
    shown.stop();
    let _gone = std::fs::remove_dir_all(&dir);
}

/// A connection's read side that never gives a byte while the sender lives.
#[cfg(unix)]
struct Silent(std::sync::mpsc::Receiver<Vec<u8>>);

#[cfg(unix)]
impl std::io::Read for Silent {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        // Blocks until the test ends and drops the sender.
        drop(self.0.recv());
        Ok(0)
    }
}

// spec BRIDGE-7.1: after one command the host does not answer, the preview says the host is not
// answering, later commands fail at once, and Stop ends the host without waiting for it
#[cfg(unix)]
#[test]
fn a_host_that_stops_answering_is_shown_and_stopped_at_once() {
    let (_keep, silent) = std::sync::mpsc::channel();
    let child = std::process::Command::new("/bin/sleep")
        .arg("600")
        .spawn()
        .unwrap();
    let mut client = Client::over(Silent(silent), std::io::sink());
    client.answer_within(Duration::ZERO);
    let mut preview = Preview::playing(Running { child, client }, "start", &[]);
    assert_eq!(crate::PreviewStatus::of(&preview).state, "playing");
    let first = preview.client().unwrap().initialize("test").unwrap_err();
    assert!(
        first.to_string().contains("did not answer in time"),
        "{first}"
    );
    assert_eq!(preview.state(), crate::PlayState::NotAnswering);
    assert_eq!(crate::PreviewStatus::of(&preview).state, "not answering");
    let next = preview.pause().unwrap_err().to_string();
    assert!(next.contains("is not answering"), "{next}");
    preview.stop();
    assert_eq!(preview.state(), crate::PlayState::Stopped);
}

/// A connection's read side holding the frames given, then silent while `_keep` lives.
#[cfg(unix)]
struct Answers(std::io::Cursor<Vec<u8>>, std::sync::mpsc::Receiver<Vec<u8>>);

#[cfg(unix)]
impl std::io::Read for Answers {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.0.read(buf)?;
        if n == 0 {
            drop(self.1.recv());
        }
        Ok(n)
    }
}

// spec BRIDGE-4.9: a breakpoint the running game refuses is not kept, so asking again is refused
// again rather than taking away one that was never set
#[cfg(unix)]
#[test]
fn a_breakpoint_the_game_refuses_is_not_kept() {
    let welcome = Message::Response {
        id: Some(Id::Number(1)),
        outcome: Ok(json!({ "capabilities": { "breakpoint/set": true } })),
    };
    let mut frames = Vec::new();
    write_frame(&mut frames, &welcome.to_bytes()).unwrap();
    for id in 2..=4 {
        let refusal = Message::Response {
            id: Some(Id::Number(id)),
            outcome: Err(RpcError::new(
                ErrorCode::InvalidParams,
                "no statement is on line 285 of weapons.qc",
            )),
        };
        write_frame(&mut frames, &refusal.to_bytes()).unwrap();
    }
    let shutdown = Message::Response {
        id: Some(Id::Number(5)),
        outcome: Ok(json!({})),
    };
    write_frame(&mut frames, &shutdown.to_bytes()).unwrap();
    let (_keep, wait) = std::sync::mpsc::channel();
    // A host that takes `shutdown` and exits, so Stop does not wait for it.
    let child = std::process::Command::new("/usr/bin/true").spawn().unwrap();
    let mut client = Client::over(Answers(std::io::Cursor::new(frames), wait), std::io::sink());
    client.initialize("test").unwrap();
    let mut preview = Preview::playing(Running { child, client }, "start", &[]);
    for _ in 0..3 {
        let refused = preview
            .toggle_breakpoint(std::path::Path::new("weapons.qc"), 285)
            .unwrap_err();
        assert!(
            refused.to_string().contains("no statement is on line 285"),
            "{refused}"
        );
        assert!(preview.debugger().breakpoints().is_empty());
    }
    preview.stop();
}

// spec BRIDGE-4.9: a breakpoint the host did not answer in time is kept, without an id, since the
// host may still set it and stop the game there
#[cfg(unix)]
#[test]
fn a_breakpoint_the_host_did_not_answer_is_kept() {
    // The host answers initialize, offering breakpoints, then nothing more.
    let welcome = Message::Response {
        id: Some(Id::Number(1)),
        outcome: Ok(json!({ "capabilities": { "breakpoint/set": true } })),
    };
    let mut frames = Vec::new();
    write_frame(&mut frames, &welcome.to_bytes()).unwrap();
    let (_keep, wait) = std::sync::mpsc::channel();
    let child = std::process::Command::new("/bin/sleep")
        .arg("600")
        .spawn()
        .unwrap();
    let mut client = Client::over(Answers(std::io::Cursor::new(frames), wait), std::io::sink());
    client.initialize("test").unwrap();
    client.answer_within(Duration::ZERO);
    let mut preview = Preview::playing(Running { child, client }, "start", &[]);
    let late = preview.toggle_breakpoint(std::path::Path::new("weapons.qc"), 286);
    assert!(
        late.unwrap_err()
            .to_string()
            .contains("did not answer in time")
    );
    let kept = preview.debugger().breakpoints();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].id, None);
    preview.stop();
}

/// The launches an embedded host started, and what each host it started was sent.
type Launches = (
    std::rc::Rc<std::cell::RefCell<(Vec<qs_engine::LaunchSpec>, u32)>>,
    std::rc::Rc<std::cell::RefCell<Vec<Seen>>>,
);

/// A session with a project over a game, its preview in the app's own window, and a sealed room
/// open as the map, called `name`; and the launches its Plays start.
fn map_session(name: &str) -> (Session<MapContext>, Launches) {
    use crate::{register, register_preview};
    use qs_map_edit::testing::{Opening, room};
    let dir = std::env::temp_dir().join(format!("qs-wb-{name}-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&dir);
    let project = dir.join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    std::fs::write(project.join("world.qc"), world()).unwrap();
    let game = dir.join("game");
    std::fs::create_dir_all(game.join("id1")).unwrap();
    std::fs::write(game.join("id1/pak0.pak"), b"PACK").unwrap();
    let mut workbench = Workbench::new(FsLoader, Config::default());
    workbench.open_project(&project).unwrap();
    let launches: Launches = (std::rc::Rc::default(), std::rc::Rc::default());
    let window = Box::new(Window {
        shows: true,
        counts: std::rc::Rc::clone(&launches.0),
        seen: std::rc::Rc::clone(&launches.1),
    });
    let config = PreviewConfig {
        host: Some(dir.join("no-host")),
        app: PathBuf::from("/nowhere/app"),
        game: Some(game),
        hexen2_game: None,
        extra: Vec::new(),
    };
    let preview = Preview::with_embedded(config, window);
    let mut registry = Registry::new();
    register(&mut registry).unwrap();
    register_preview(&mut registry).unwrap();
    let mut session = Session::new(MapContext::new(workbench, preview), registry);
    let map = room(name, "wall", Opening::Sealed);
    session.execute(MAP_OPEN, json!({ "path": map })).unwrap();
    (session, launches)
}

// No spec statement: L-88: map.play_from_here in deathmatch with three bots, the game
// preview.set_game chose, starts the game with a deathmatch's slots and the three bots, and puts
// the player at the map's start; the host brings the bots in as its first frame runs
// (`qs-game`'s `a_deathmatch_with_three_bots_spawns_the_player_and_the_bots`)
#[test]
fn play_from_here_in_deathmatch_starts_the_player_and_three_bots() {
    use crate::SET_GAME;
    use crate::map::play_from_here::MAP_PLAY_FROM_HERE;
    let (mut session, (counts, seen)) = map_session("dm-bots");
    session
        .execute(
            SET_GAME,
            json!({ "game": { "mode": "deathmatch", "bots": 3 } }),
        )
        .unwrap();
    session.execute(MAP_PLAY_FROM_HERE, json!({})).unwrap();
    let counts = counts.borrow();
    let spec = &counts.0[0];
    assert_eq!(
        spec.extra,
        [
            "-listen",
            "8",
            "--bots",
            "3",
            "--definition",
            "quake",
            "--engine",
            "vanilla"
        ]
    );
    let words = spec.extra.join(" ");
    assert!(!words.contains("--rules"), "deathmatch is -listen's own");
    let seen = seen.borrow();
    let sent = seen[0].lock().unwrap();
    assert!(
        sent.iter().any(|(method, _)| method == "player/spawn_at"),
        "the player was put at the start: {sent:?}"
    );
}

// spec DIFF-3.2: preview.play and map.play_from_here start the host at the skill their game
// gives, `--skill` and its number, so the new game's `skill` setting is it (qs-tests'
// `play_skill`); with none the host starts at the game's own
#[test]
fn a_play_starts_the_host_at_the_skill_given() {
    use crate::map::play_from_here::MAP_PLAY_FROM_HERE;
    use crate::preview::PLAY;
    let (mut session, (counts, _)) = map_session("skill");
    session
        .execute(PLAY, json!({ "game": { "skill": "easy" } }))
        .unwrap();
    session
        .execute(PLAY, json!({ "game": { "skill": "hard" } }))
        .unwrap();
    session
        .execute(MAP_PLAY_FROM_HERE, json!({ "game": { "skill": "hard" } }))
        .unwrap();
    session.execute(MAP_PLAY_FROM_HERE, json!({})).unwrap();
    let counts = counts.borrow();
    let extra: Vec<&[String]> = counts.0.iter().map(|spec| spec.extra.as_slice()).collect();
    assert_eq!(
        extra,
        [
            [
                "--skill",
                "0",
                "--definition",
                "quake",
                "--engine",
                "vanilla"
            ]
            .as_slice(),
            [
                "--skill",
                "2",
                "--definition",
                "quake",
                "--engine",
                "vanilla"
            ]
            .as_slice(),
            [
                "--skill",
                "2",
                "--definition",
                "quake",
                "--engine",
                "vanilla"
            ]
            .as_slice(),
            ["--definition", "quake", "--engine", "vanilla"].as_slice(),
        ]
    );
}

// No spec statement: L-147: what the toolbar said of a reload is cleared by the next action,
// pause, step, resume or restart, each through the host
#[test]
fn the_reload_status_is_cleared_by_the_next_action() {
    use crate::preview::PreviewError;
    let (mut preview, _) = playing_test();
    type Action = fn(&mut Preview) -> Result<(), PreviewError>;
    let actions: [Action; 4] = [
        Preview::pause,
        Preview::step,
        Preview::resume,
        Preview::restart,
    ];
    for action in actions {
        preview.set_status("Reloaded 0.0 s after save".to_owned());
        action(&mut preview).unwrap();
        assert_eq!(preview.status(), None);
    }
}

// spec ENGT-3.17: a project whose target changed to FTEQW while its game runs is not reloaded into
// that game, which keeps its own engine, and the message says to play it again
#[test]
fn a_reload_for_another_engine_asks_for_a_restart() {
    use crate::preview::{OnLoss, PreviewError};
    let (mut preview, _) = playing_test();
    let dir = game_project(
        "reload-engine",
        &system_defs(),
        "progs.dat",
        Some("quake"),
        "id1",
    );
    let manifest = dir.join("project/quakec.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    let fte = text.replace("[project]\n", "[project]\ntarget = \"fte\"\n");
    std::fs::write(&manifest, fte).unwrap();
    let mut workbench = Workbench::new(FsLoader, crate::Config::default());
    workbench.open_project(&dir.join("project")).unwrap();
    let error = preview.reload(&mut workbench, OnLoss::Reload).unwrap_err();
    assert!(matches!(error, PreviewError::OtherProfile), "{error}");
    assert!(error.to_string().contains("play it again"));
}

// No spec statement: L-147: a save is what the next reload measures from, once; a reload with
// no save since measures from none
#[test]
fn a_reload_measures_from_the_save_once() {
    let dir = std::env::temp_dir().join(format!("qs-wb-saved-at-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("progs.src"), "progs.dat\nmain.qc\n").unwrap();
    std::fs::write(dir.join("main.qc"), world()).unwrap();
    let mut workbench = Workbench::new(FsLoader, crate::Config::default());
    workbench.open_project(&dir).unwrap();
    assert!(workbench.take_saved_at().is_none());
    workbench.save(&dir.join("main.qc")).unwrap();
    assert!(workbench.take_saved_at().is_some());
    assert!(workbench.take_saved_at().is_none());
}

// spec QCD-7.124: a model or sound precached by a literal or a constant string global that is in
// neither the project nor the game is a W0327 warning at the call once the game is known; Play
// still starts, and a Play that fails naming such a file says the call that precaches it
#[test]
fn a_precached_file_the_game_lacks_is_warned_and_named_when_play_fails() {
    use crate::preview::{PreviewConfig, PreviewError};
    let dir = std::env::temp_dir().join(format!("qs-wb-precached-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&dir);
    let project = dir.join("project");
    std::fs::create_dir_all(project.join("progs")).unwrap();
    std::fs::write(project.join("progs.src"), "progs.dat\ndefs.qc\nworld.qc\n").unwrap();
    std::fs::write(project.join("defs.qc"), system_defs()).unwrap();
    let world = |models: &str| {
        format!(
            "void(string s) precache_model = #20;\nvoid(string s) precache_sound = #19;\n\
             void() worldspawn = {{\n{models}precache_sound (\"gone.wav\");\n}};\n"
        )
    };
    let kept = "precache_model (\"progs/here.mdl\");\nprecache_model (\"progs/game.mdl\");\n";
    std::fs::write(project.join("world.qc"), world(kept)).unwrap();
    std::fs::write(project.join("progs/here.mdl"), b"IDPO").unwrap();
    // A full game (FS-4.2) whose id1 has an empty PAK and a loose model (FS-6.1).
    let game = dir.join("game");
    std::fs::create_dir_all(game.join("id1/progs")).unwrap();
    std::fs::create_dir_all(game.join("id1/gfx")).unwrap();
    let pop: Vec<u8> = qs_vfs::FS_POP_TABLE
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect();
    std::fs::write(game.join("id1").join(qs_vfs::FS_POP_PATH), pop).unwrap();
    let mut pak = b"PACK".to_vec();
    pak.extend_from_slice(&12_i32.to_le_bytes());
    pak.extend_from_slice(&0_i32.to_le_bytes());
    std::fs::write(game.join("id1/pak0.pak"), pak).unwrap();
    std::fs::write(game.join("id1/progs/game.mdl"), b"IDPO").unwrap();
    let mut workbench = Workbench::new(FsLoader, Config::default());
    workbench.open_project(&project).unwrap();
    let warned = |workbench: &Workbench<FsLoader>| -> Vec<String> {
        workbench
            .problems()
            .iter()
            .filter(|p| p.diagnostic.code == qc_ide::Code::W0327)
            .map(|p| format!("{}: {}", p.location.line(), p.diagnostic.message))
            .collect()
    };
    assert!(warned(&workbench).is_empty(), "no game is known yet");
    workbench.set_game_base(Some(game.clone()));
    assert_eq!(
        warned(&workbench),
        ["6: sound/gone.wav is in neither the project nor the game"]
    );
    // The game in the app's window, which stops as id's does on a model it cannot load.
    let failing = |why: &str| {
        Preview::with_embedded(
            PreviewConfig {
                host: Some(dir.join("no-host")),
                app: PathBuf::from("/nowhere/app"),
                game: Some(game.clone()),
                hexen2_game: None,
                extra: Vec::new(),
            },
            Box::new(Stops(why.to_owned())),
        )
    };
    let mut preview = failing("the window is closed");
    let error = preview
        .play(&mut workbench, None, crate::GameOptions::default())
        .unwrap_err();
    assert!(
        matches!(error, PreviewError::Launch(_)),
        "a failure that names no missing file is as it was: {error}"
    );

    let lacking = format!("{kept}precache_model (\"progs/sight.spr\");\n");
    std::fs::write(project.join("world.qc"), world(&lacking)).unwrap();
    workbench.open_project(&project).unwrap();
    assert_eq!(warned(&workbench).len(), 2, "{:?}", warned(&workbench));
    let mut preview = failing("client: Model progs/sight.spr not found");
    let error = preview
        .play(&mut workbench, None, crate::GameOptions::default())
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "the game did not start: client: Model progs/sight.spr not found: world.qc:6 \
         precaches progs/sight.spr, which is in neither the project nor the game"
    );
    let said: Vec<_> = preview.console().map(|line| line.text.clone()).collect();
    assert!(
        said.iter().any(|line| line.contains("world.qc:6")),
        "{said:?}"
    );

    // L-192: a constant string global's value is as fixed as a literal, at the call.
    let named = format!(
        "string SEXP_SMALL = \"progs/s_exp_small.spr\";\n{}",
        world(&format!("{kept}precache_model (SEXP_SMALL);\n"))
    );
    std::fs::write(project.join("world.qc"), named).unwrap();
    workbench.open_project(&project).unwrap();
    assert!(
        warned(&workbench).contains(
            &"7: progs/s_exp_small.spr is in neither the project nor the game".to_owned()
        ),
        "{:?}",
        warned(&workbench)
    );
    let mut preview = failing("client: Model progs/s_exp_small.spr not found");
    let error = preview
        .play(&mut workbench, None, crate::GameOptions::default())
        .unwrap_err();
    assert!(
        error.to_string().ends_with(
            "world.qc:7 precaches progs/s_exp_small.spr, which is in neither the project \
                        nor the game"
        ),
        "{error}"
    );
}

/// A game in the app's window that stops as it starts, saying why.
struct Stops(String);

impl qs_engine::EmbeddedHost for Stops {
    fn shows(&self) -> bool {
        true
    }

    fn start(
        &mut self,
        _spec: &qs_engine::LaunchSpec,
        _client_name: &str,
    ) -> Result<Client, qs_engine::LaunchError> {
        Err(qs_engine::LaunchError::Embedded(self.0.clone()))
    }

    fn stop(&mut self) {}
}

/// A project at `<dir>/project` whose `world.qc` is `defs` and a `worldspawn`, its `progs.src`
/// declaring `output` and its `quakec.toml`, when `game` is given, stating that game; and a
/// folder at `<dir>/game` holding `base/pak0.pak`, which makes it a game of that base (FS-6.1,
/// H2-9).
fn game_project(name: &str, defs: &str, output: &str, game: Option<&str>, base: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("qs-wb-game-{name}-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&dir);
    let project = dir.join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("progs.src"), format!("{output}\nworld.qc\n")).unwrap();
    std::fs::write(
        project.join("world.qc"),
        format!("{defs}void() worldspawn = {{}};\n"),
    )
    .unwrap();
    if let Some(game) = game {
        std::fs::write(
            project.join("quakec.toml"),
            format!(
                "[project]\ngame = \"{game}\"\n\n[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n"
            ),
        )
        .unwrap();
    }
    std::fs::create_dir_all(dir.join("game").join(base)).unwrap();
    std::fs::write(dir.join("game").join(base).join("pak0.pak"), b"PACK").unwrap();
    dir
}

/// A Play of the project at `<dir>/project` over the game at `<dir>/game` in the app's own
/// window; what it answered, and the launch it asked for when it played.
fn play_project(dir: &Path) -> (Result<(), PreviewError>, Option<qs_engine::LaunchSpec>) {
    play_module(dir, None)
}

/// [`play_project`] of the module called `module` alone, when it names one (L-152).
fn play_module(
    dir: &Path,
    module: Option<&str>,
) -> (Result<(), PreviewError>, Option<qs_engine::LaunchSpec>) {
    let (played, spec, _) = play_on(dir, module, Some("start"));
    (played, spec)
}

/// [`play_module`] on `map`, or on none, with the status Play said.
fn play_on(
    dir: &Path,
    module: Option<&str>,
    map: Option<&str>,
) -> (
    Result<(), PreviewError>,
    Option<qs_engine::LaunchSpec>,
    Option<String>,
) {
    let mut workbench = Workbench::new(FsLoader, Config::default());
    workbench.open_project(&dir.join("project")).unwrap();
    workbench.choose_module(module.map(str::to_owned)).unwrap();
    let counts: std::rc::Rc<std::cell::RefCell<(Vec<qs_engine::LaunchSpec>, u32)>> =
        std::rc::Rc::default();
    let config = PreviewConfig {
        host: None,
        app: PathBuf::from("/nowhere/app"),
        game: Some(dir.join("game")),
        hexen2_game: None,
        extra: Vec::new(),
    };
    let window = Box::new(Window {
        shows: true,
        counts: std::rc::Rc::clone(&counts),
        seen: std::rc::Rc::default(),
    });
    let mut preview = Preview::with_embedded(config, window);
    let played = preview.play(
        &mut workbench,
        map.map(str::to_owned),
        crate::GameOptions::default(),
    );
    let status = preview.status().map(str::to_owned);
    preview.stop();
    let spec = counts.borrow().0.first().cloned();
    (played, spec, status)
}

/// The words after `--definition` in a launch's extra words.
fn definition(spec: &qs_engine::LaunchSpec) -> Option<&str> {
    let at = spec.extra.iter().position(|word| word == "--definition")?;
    spec.extra.get(at.checked_add(1)?).map(String::as_str)
}

// spec PRJ-3.15, PRJ-3.7, QW-1.1, QW-1.2: a bare project whose progs.src declares qwprogs.dat is
// QuakeWorld's, writes build/<mod>/qwprogs.dat, and plays as QuakeWorld; one whose program has
// QuakeWorld's header CRC is QuakeWorld's after its build, whatever file it declares
#[test]
fn a_quakeworld_program_plays_as_quakeworld() {
    let qw = system_defs_of(SystemDefs::QUAKE_WORLD);
    let declared = game_project("qw-declared", &qw, "qwprogs.dat", None, "id1");
    let (played, spec) = play_project(&declared);
    played.unwrap();
    let spec = spec.unwrap();
    assert_eq!(definition(&spec), Some("quakeworld"));
    assert!(declared.join("project/build/project/qwprogs.dat").is_file());
    assert!(!declared.join("project/build/project/progs.dat").exists());

    let by_header = game_project("qw-header", &qw, "progs.dat", None, "id1");
    let mut workbench = Workbench::new(FsLoader, Config::default());
    workbench.open_project(&by_header.join("project")).unwrap();
    assert_eq!(
        workbench.project_game(),
        qc_progs::Game::Quake,
        "nothing built yet"
    );
    workbench.build().unwrap();
    assert_eq!(workbench.project_game(), qc_progs::Game::QuakeWorld);
    let (played, spec) = play_project(&by_header);
    played.unwrap();
    assert_eq!(definition(&spec.unwrap()), Some("quakeworld"));

    let quake = system_defs();
    let plain = game_project("quake", &quake, "progs.dat", None, "id1");
    let (played, spec) = play_project(&plain);
    played.unwrap();
    assert_eq!(definition(&spec.unwrap()), Some("quake"));
}

// spec ENGT-3.17, FTEVM-1.1: the host is told the project's engine, so a project for FTEQW plays
// with FTE's opcodes and one for vkQuake with vkQuake's limits; DarkPlaces is told by its own name
#[test]
fn the_host_is_told_the_projects_engine() {
    for (target, engine) in [
        ("fte", "fteqw"),
        ("quake", "vanilla"),
        ("vkquake", "vkquake"),
        ("dp", "darkplaces"),
    ] {
        let name = format!("engine-{target}");
        let dir = game_project(&name, &system_defs(), "progs.dat", Some("quake"), "id1");
        let manifest = dir.join("project/quakec.toml");
        let text = std::fs::read_to_string(&manifest).unwrap();
        let project = format!("[project]\ntarget = \"{target}\"\n");
        std::fs::write(&manifest, text.replace("[project]\n", &project)).unwrap();
        let (played, spec) = play_project(&dir);
        played.unwrap();
        let extra = spec.unwrap().extra;
        let words = ["--definition", "quake", "--engine", engine];
        assert!(extra.windows(4).any(|told| told == words), "{extra:?}");
    }
}

// spec PRJ-3.15, PRJ-3.7: each module has its own game, as Team Fortress builds Quake and
// QuakeWorld programs from one source (L-172); each module's Play runs its game from the folder
// the project's mod names, whatever folder the module builds to (L-173); a HexenC project is
// Hexen II's before its first build (L-176)
#[test]
fn each_module_plays_its_own_game_from_the_mods_folder() {
    let dir = game_project("modules", "", "progs.dat", None, "id1");
    let project = dir.join("project");
    std::fs::write(project.join("lan.src"), "progs.dat\nlan.qc\n").unwrap();
    std::fs::write(
        project.join("lan.qc"),
        format!("{}void() worldspawn = {{}};\n", system_defs()),
    )
    .unwrap();
    std::fs::write(project.join("qw.src"), "progs.dat\nqw.qc\n").unwrap();
    std::fs::write(
        project.join("qw.qc"),
        format!(
            "{}void() worldspawn = {{}};\n",
            system_defs_of(SystemDefs::QUAKE_WORLD)
        ),
    )
    .unwrap();
    std::fs::write(
        project.join("quakec.toml"),
        "[project]\nmod = \"fortress\"\n\n\
         [[module]]\nname = \"lan\"\nkind = \"ssqc\"\nsrc = \"lan.src\"\n\
         output = \"build/lan/progs.dat\"\n\n\
         [[module]]\nname = \"qw\"\nkind = \"ssqc\"\nsrc = \"qw.src\"\n\
         output = \"build/qw/qwprogs.dat\"\n",
    )
    .unwrap();
    let mut workbench = Workbench::new(FsLoader, Config::default());
    workbench.open_project(&project).unwrap();
    assert_eq!(
        workbench.module_profile("lan").game(),
        qc_progs::Game::Quake
    );
    assert_eq!(
        workbench.module_profile("qw").game(),
        qc_progs::Game::QuakeWorld,
        "by its output"
    );
    let (played, spec) = play_module(&dir, Some("lan"));
    played.unwrap();
    let spec = spec.unwrap();
    assert_eq!(definition(&spec), Some("quake"));
    assert_eq!(spec.run_root.game.as_deref(), Some("fortress"));
    assert!(project.join("build/fortress/progs.dat").is_file());
    let (played, spec) = play_module(&dir, Some("qw"));
    played.unwrap();
    assert_eq!(definition(&spec.unwrap()), Some("quakeworld"));
    assert!(project.join("build/fortress/qwprogs.dat").is_file());

    let hexen = game_project("hexenc", "", "progs.dat", None, "data1");
    let project = hexen.join("project");
    std::fs::remove_file(project.join("world.qc")).unwrap();
    std::fs::write(project.join("progs.src"), "progs.dat\nworld.hc\n").unwrap();
    std::fs::write(project.join("world.hc"), world()).unwrap();
    let mut workbench = Workbench::new(FsLoader, Config::default());
    workbench.open_project(&project).unwrap();
    assert_eq!(
        workbench.project_game(),
        qc_progs::Game::Hexen2,
        "before a build"
    );
    let info = workbench.project_info().unwrap();
    assert_eq!(info.modules[0].engine, "hexen2");
}

// spec PRJ-3.19, PRJ-2.24: a program built with Quake's definitions in a project that states
// QuakeWorld is refused, naming both games, and nothing is started; one with no game's
// definitions is refused naming the game's definitions file
#[test]
fn a_program_built_for_another_game_is_not_played() {
    let quake = system_defs();
    let dir = game_project("wrong", &quake, "progs.dat", Some("quakeworld"), "id1");
    let (played, spec) = play_project(&dir);
    let error = played.unwrap_err();
    assert!(
        matches!(
            &error,
            PreviewError::WrongGame {
                built_for: qc_progs::Game::Quake,
                plays: qc_progs::Game::QuakeWorld,
                ..
            }
        ),
        "{error}"
    );
    let text = error.to_string();
    assert!(
        text.contains("is built for Quake, and the project is for QuakeWorld"),
        "{text}"
    );
    assert!(text.contains("game = \"quake\""), "{text}");
    assert!(spec.is_none(), "no game was started");

    for (game, file) in [
        ("quakeworld", "defs.qc"),
        ("hexen2", "global.hc and entity.hc"),
    ] {
        let base = if game == "hexen2" { "data1" } else { "id1" };
        let dir = game_project(&format!("empty-{game}"), "", "progs.dat", Some(game), base);
        let (played, spec) = play_project(&dir);
        let error = played.unwrap_err();
        assert!(
            matches!(&error, PreviewError::NoSystemDefinitions { .. }),
            "{error}"
        );
        let text = error.to_string();
        assert!(
            text.contains(&format!("{file} first in progs.src")),
            "{text}"
        );
        assert!(!text.contains("progdefs.h"), "{text}");
        assert!(spec.is_none(), "no game was started");
    }
}

// spec PRJ-3.15, H2-9.1: a Hexen II project plays as Hexen II over a folder with data1, linked as
// data1 in its run root
// spec PRJ-3.14: a folder with only Quake's id1 is Quake's install, never Hexen II's: a Hexen II
// project then plays over a Hexen II install found on the machine, or says none was found
#[test]
fn a_hexen2_project_plays_over_data1() {
    let h2 = system_defs_of(SystemDefs::HEXEN2_V112);
    // PRJ-3.19: built in Hexen II's format, as the empty Hexen II starter is, so its CRC is
    // Hexen II's.
    let hexen2_format = |dir: &Path| {
        std::fs::write(
            dir.join("project/quakec.toml"),
            "[project]\ndialect = \"fteqcc\"\ngame = \"hexen2\"\n\n[[module]]\nkind = \"ssqc\"\n\
             src = \"progs.src\"\noptions = [\"-Thexen2\"]\n",
        )
        .unwrap();
    };
    let dir = game_project("h2", &h2, "progs.dat", Some("hexen2"), "data1");
    hexen2_format(&dir);
    let (played, spec) = play_project(&dir);
    played.unwrap();
    let spec = spec.unwrap();
    assert_eq!(definition(&spec), Some("hexen2"));
    assert!(spec.run_root.path.join("data1").exists());
    assert!(!spec.run_root.path.join("id1").exists());

    // spec H2-27.15: with no map and a window, Play says Hexen II is at its menu, no level
    // running
    let (played, _, status) = play_on(&dir, None, None);
    played.unwrap();
    let status = status.unwrap();
    assert!(status.contains("at its menu with no level"), "{status}");

    let quake_only = game_project("h2-on-quake", &h2, "progs.dat", Some("hexen2"), "id1");
    hexen2_format(&quake_only);
    let (played, spec) = play_project(&quake_only);
    match played {
        Ok(()) => {
            let spec = spec.unwrap();
            assert!(spec.run_root.path.join("data1").exists());
            assert!(!spec.run_root.path.join("id1").exists());
        }
        Err(error) => {
            assert!(
                matches!(
                    &error,
                    PreviewError::NoGame {
                        folder: None,
                        title: qs_install::Title::Hexen2,
                    }
                ),
                "{error}"
            );
            assert!(spec.is_none());
        }
    }
}

/// A `worldspawn` that does nothing after Quake's system definitions, which a program needs to
/// be played (PRJ-3.19).
fn world() -> String {
    format!("{}void() worldspawn = {{}};\n", system_defs())
}

// spec AGPLAY-1.9: game.act sends input then advance, frames 1 when absent, and answers
// advance's answer; a paused game stays paused between calls, as nothing it sends resumes it;
// a call it refuses, frames outside 1 to 720 among them, sends nothing
#[test]
fn game_act_plays_frames_and_keeps_a_paused_game_paused() {
    let (mut preview, seen) = playing_test();
    preview.pause().unwrap();
    let mut registry = Registry::new();
    register_engine(&mut registry).unwrap();
    let context = Context {
        workbench: Workbench::new(FsLoader, Config::default()),
        preview,
    };
    let mut session = Session::new(context, registry);
    let first = session
        .execute(
            GAME_ACT,
            json!({ "buttons": ["forward", "jump"], "turn": { "by": [0.0, 45.0] }, "frames": 36 }),
        )
        .unwrap();
    assert_eq!(first["frames"], 36);
    assert_eq!(first["end"], "done");
    assert_eq!(
        first["state"]["player"], "no_level",
        "with the digest (AGPLAY-2.7)"
    );
    assert_eq!(session.context().preview.state(), PlayState::Paused);
    let second = session.execute(GAME_ACT, json!({ "impulse": 2 })).unwrap();
    assert_eq!(second["frames"], 1, "one frame when none is asked");
    assert_eq!(session.context().preview.state(), PlayState::Paused);
    let sent = seen.lock().unwrap();
    let methods: Vec<&str> = sent.iter().map(|(method, _)| method.as_str()).collect();
    assert_eq!(methods, ["pause", "input", "advance", "input", "advance"]);
    assert_eq!(
        sent[1].1,
        json!({ "buttons": ["forward", "jump"], "turn": { "by": [0.0, 45.0] } })
    );
    assert_eq!(sent[3].1, json!({ "impulse": 2 }));
    drop(sent);
    for refused in [
        json!({ "buttons": ["fly"] }),
        json!({ "buttons": ["attack"], "frames": 0 }),
        json!({ "buttons": ["attack"], "impulse": 7, "frames": 721 }),
    ] {
        assert!(
            session.execute(GAME_ACT, refused.clone()).is_err(),
            "{refused}"
        );
    }
    assert_eq!(
        seen.lock().unwrap().len(),
        5,
        "a refused call sends nothing, so the buttons stay as they were"
    );
}

// spec AGPLAY-3.9: game.act passes until on to advance and with no frames runs up to 720;
// an until it cannot wait on is refused before anything is sent: an empty list, more than 16
// conditions, an unknown condition, a negative distance
#[test]
fn game_act_passes_until_on() {
    let (preview, seen) = playing_test();
    let mut registry = Registry::new();
    register_engine(&mut registry).unwrap();
    let context = Context {
        workbench: Workbench::new(FsLoader, Config::default()),
        preview,
    };
    let mut session = Session::new(context, registry);
    let until = json!([{ "on": "death" }, { "on": "near", "edict": 4, "distance": 32.0 }]);
    let ended = session
        .execute(GAME_ACT, json!({ "buttons": ["forward"], "until": until }))
        .unwrap();
    assert_eq!(ended["frames"], 720, "720 frames with until and none asked");
    let waited = json!([{ "on": "level_end" }]);
    session
        .execute(GAME_ACT, json!({ "frames": 50, "until": waited }))
        .unwrap();
    let sent = seen.lock().unwrap().len();
    let many = vec![json!({ "on": "damage" }); 17];
    for refused in [
        json!({ "until": [] }),
        json!({ "until": many }),
        json!({ "until": [{ "on": "fly" }] }),
        json!({ "until": [{ "on": "near", "point": [0, 0, 0], "distance": -1 }] }),
    ] {
        assert!(
            session.execute(GAME_ACT, refused.clone()).is_err(),
            "{refused}"
        );
    }
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), sent, "a refused call sends nothing");
    let advances: Vec<&Value> = seen
        .iter()
        .filter(|(method, _)| method == "advance")
        .map(|(_, params)| params)
        .collect();
    assert_eq!(
        advances,
        [
            &json!({ "frames": 720, "until": until }),
            &json!({ "frames": 50, "until": waited }),
        ]
    );
}

// spec AGPLAY-3.9: game.checkpoint and game.restore send their bridge commands with the name
// and answer their answers
#[test]
fn game_checkpoint_and_restore_send_the_name() {
    let (preview, seen) = playing_test();
    let mut registry = Registry::new();
    register_engine(&mut registry).unwrap();
    let context = Context {
        workbench: Workbench::new(FsLoader, Config::default()),
        preview,
    };
    let mut session = Session::new(context, registry);
    let kept = session
        .execute(GAME_CHECKPOINT, json!({ "name": "before the door" }))
        .unwrap();
    assert_eq!(kept["name"], "before the door");
    let restored = session
        .execute(GAME_RESTORE, json!({ "name": "before the door" }))
        .unwrap();
    assert_eq!(restored["player"], "no_level");
    assert!(session.execute(GAME_RESTORE, json!({})).is_err());
    let sent = seen.lock().unwrap();
    assert_eq!(
        *sent,
        [
            (
                "checkpoint".to_owned(),
                json!({ "name": "before the door" })
            ),
            ("restore".to_owned(), json!({ "name": "before the door" })),
        ]
    );
}

// spec AGPLAY-6.1: game.find_exit sends find_exit with the frames, none when absent, and answers its
// answer; frames out of range are refused before anything is sent
#[test]
fn game_find_exit_sends_the_frames() {
    let (preview, seen) = playing_test();
    let mut registry = Registry::new();
    register_engine(&mut registry).unwrap();
    let context = Context {
        workbench: Workbench::new(FsLoader, Config::default()),
        preview,
    };
    let mut session = Session::new(context, registry);
    let played = session
        .execute(GAME_FIND_EXIT, json!({ "frames": 300 }))
        .unwrap();
    assert_eq!(played["state"]["player"], "no_level");
    session.execute(GAME_FIND_EXIT, json!({})).unwrap();
    for frames in [0, 721] {
        let params = json!({ "frames": frames });
        assert!(session.execute(GAME_FIND_EXIT, params).is_err(), "{frames}");
    }
    let sent = seen.lock().unwrap();
    assert_eq!(
        *sent,
        [
            ("find_exit".to_owned(), json!({ "frames": 300 })),
            ("find_exit".to_owned(), json!({})),
        ]
    );
}

// spec AGPLAY-4.19: game.goto sends goto with the point or the edict and the frames, none when
// absent, and answers its answer; both places, neither, a point that is not finite and frames
// out of range are refused before anything is sent
// spec AGPLAY-4.24: game.goto sends foes only when it is pass, and refuses another word
#[test]
fn game_go_to_sends_the_place() {
    let (preview, seen) = playing_test();
    let mut registry = Registry::new();
    register_engine(&mut registry).unwrap();
    let context = Context {
        workbench: Workbench::new(FsLoader, Config::default()),
        preview,
    };
    let mut session = Session::new(context, registry);
    let walked = session
        .execute(
            GAME_GOTO,
            json!({ "point": [64, -32, 24.5], "frames": 300 }),
        )
        .unwrap();
    assert_eq!(walked["frames"], 300);
    assert_eq!(walked["state"]["player"], "no_level");
    session.execute(GAME_GOTO, json!({ "edict": 12 })).unwrap();
    session
        .execute(GAME_GOTO, json!({ "edict": 12, "foes": "stop" }))
        .unwrap();
    session
        .execute(GAME_GOTO, json!({ "edict": 12, "foes": "pass" }))
        .unwrap();
    for params in [
        json!({ "edict": 12, "foes": "fight" }),
        json!({ "point": [0, 0, 0], "edict": 12 }),
        json!({}),
        json!({ "point": [0, 0, 1e39] }),
        json!({ "edict": 12, "frames": 0 }),
        json!({ "edict": 12, "frames": 721 }),
    ] {
        assert!(
            session.execute(GAME_GOTO, params.clone()).is_err(),
            "{params}"
        );
    }
    let neither = session.execute(GAME_GOTO, json!({})).unwrap_err();
    assert!(
        neither
            .to_string()
            .contains("point takes a list of three finite numbers, or an edict in its place"),
        "{neither}"
    );
    let sent = seen.lock().unwrap();
    assert_eq!(
        *sent,
        [
            (
                "goto".to_owned(),
                json!({ "point": [64.0, -32.0, 24.5], "frames": 300 })
            ),
            ("goto".to_owned(), json!({ "edict": 12 })),
            ("goto".to_owned(), json!({ "edict": 12 })),
            ("goto".to_owned(), json!({ "edict": 12, "foes": "pass" })),
        ]
    );
}

// spec AGPLAY-2.7: game.state sends state with the radius and the look asked, neither when
// absent, and answers
// the digest; a radius not above 0 is refused before anything is sent
#[test]
fn game_state_reads_the_digest() {
    let (preview, seen) = playing_test();
    let mut registry = Registry::new();
    register_engine(&mut registry).unwrap();
    let context = Context {
        workbench: Workbench::new(FsLoader, Config::default()),
        preview,
    };
    let mut session = Session::new(context, registry);
    let digest = session.execute(GAME_STATE, json!({})).unwrap();
    assert_eq!(digest["player"], "no_level");
    session
        .execute(GAME_STATE, json!({ "radius": 256.5 }))
        .unwrap();
    session
        .execute(GAME_STATE, json!({ "look": "close" }))
        .unwrap();
    for refused in [
        json!({ "radius": 0 }),
        json!({ "radius": -3 }),
        json!({ "look": "hard" }),
    ] {
        assert!(
            session.execute(GAME_STATE, refused.clone()).is_err(),
            "{refused}"
        );
    }
    let sent = seen.lock().unwrap();
    let states: Vec<&Value> = sent
        .iter()
        .filter(|(method, _)| method == "state")
        .map(|(_, params)| params)
        .collect();
    assert_eq!(
        states,
        [
            &json!({}),
            &json!({ "radius": 256.5 }),
            &json!({ "look": "close" }),
        ]
    );
}
