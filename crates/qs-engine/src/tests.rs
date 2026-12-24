// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::fs;
use std::io::{BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use interprocess::local_socket::traits::Listener as _;
use interprocess::local_socket::{GenericFilePath, ListenerOptions, ToFsName as _};
use qs_bridge::{
    Answer, Capabilities, ErrorCode, Host, HostInfo, Id, Message, Session, event, read_frame,
    write_frame,
};
use qs_install::{GameBase, GameDir};
use serde_json::{Value, json};

use crate::{
    BreakpointId, Buildable, BuiltOn, Client, ClientError, Flavour, InspectWhat, LaunchError,
    LaunchSpec, RunRoot, RunRootError, StepKind, WindowPlacement, locate_host, prepare_run_root,
};

/// A folder removed when the test ends.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("qs-engine-{name}-{}", std::process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir).unwrap();
        }
        fs::create_dir_all(&dir).unwrap();
        Self(dir.canonicalize().unwrap())
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _gone = fs::remove_dir_all(&self.0);
    }
}

/// A stand-in install under `dir`: `<dir>/install/<base>/id1/pak0.pak`, and for the rerelease
/// a `QuakeEX.kpf`.
fn install(dir: &Path, base: &str, kpf: bool) -> GameBase {
    let path = dir.join("install").join(base);
    let id1 = path.join("id1");
    fs::create_dir_all(&id1).unwrap();
    fs::write(id1.join("pak0.pak"), b"PACK").unwrap();
    let kpf = kpf.then(|| {
        let file = path.join("QuakeEX.kpf");
        fs::write(&file, b"PK").unwrap();
        file
    });
    GameBase {
        path,
        id1: id1.clone(),
        pak0: id1.join("pak0.pak"),
        pak1: None,
        game_dirs: Vec::new(),
        kpf,
    }
}

fn resolves_to(link: &Path, target: &Path) -> bool {
    fs::canonicalize(link).is_ok_and(|resolved| resolved == fs::canonicalize(target).unwrap())
}

// ADR-0008: a run root links id1 to the install's and the mod to its build output, which it
// makes, and writes nothing inside the install
#[test]
fn a_run_root_links_the_install_and_the_mod() {
    let dir = TempDir::new("root");
    let base = install(&dir.0, "quake", false);
    let project = dir.0.join("project");
    let root = prepare_run_root(&project, Flavour::Original, &base, "mymod", None).unwrap();
    assert_eq!(root.path, project.join("build/run/original"));
    assert_eq!(root.game.as_deref(), Some("mymod"));
    assert_eq!(root.kpf, None);
    assert!(resolves_to(&root.path.join("id1"), &base.id1));
    assert!(resolves_to(
        &root.path.join("mymod"),
        &project.join("build/mymod")
    ));
    let in_install: Vec<_> = fs::read_dir(&base.id1).unwrap().collect();
    assert_eq!(in_install.len(), 1, "only pak0.pak, as it was");
    assert_eq!(Flavour::Rerelease.dir_name(), "rerelease");
}

// spec AGPLAY-5.1: a request that may make the bots' graph waits AGPLAY_GRAPH_WAITS times as
// long as another; a client set to wait for nothing waits for nothing on either
#[test]
fn a_request_that_makes_the_graph_waits_longer() {
    let mut client = Client::over(std::io::empty(), std::io::sink());
    let usual = client.waits_for("shutdown");
    assert_eq!(usual, Duration::from_secs(30));
    for method in ["state", "restore", "goto"] {
        assert_eq!(client.waits_for(method), usual * 20, "{method}");
    }
    assert_eq!(client.waits_for("advance"), usual);
    client.answer_within(Duration::ZERO);
    assert_eq!(client.waits_for("state"), Duration::ZERO);
}

// ADR-0008: the rerelease's run root links QuakeEX.kpf on macOS and Linux, and passes it with
// -kpf on Windows, where a junction cannot link a file
#[test]
fn the_rerelease_root_has_the_kpf() {
    let dir = TempDir::new("kpf");
    let base = install(&dir.0, "rerelease", true);
    let project = dir.0.join("project");
    let root = prepare_run_root(&project, Flavour::Rerelease, &base, "mymod", None).unwrap();
    if cfg!(windows) {
        assert_eq!(root.kpf, base.kpf);
    } else {
        assert_eq!(root.kpf, None);
        assert!(resolves_to(
            &root.path.join("QuakeEX.kpf"),
            base.kpf.as_ref().unwrap()
        ));
    }
    // The original game has no kpf to link.
    let original = prepare_run_root(&project, Flavour::Original, &base, "mymod", None).unwrap();
    assert!(!original.path.join("QuakeEX.kpf").exists());
}

// P3-06: a broken or wrongly targeted link is repaired before the next launch; a real folder
// in a link's place is left alone and refused, as is a mod name that is a path
#[test]
fn run_root_links_are_repaired() {
    let dir = TempDir::new("repair");
    let base = install(&dir.0, "quake", false);
    let other = install(&dir.0, "other", false);
    let project = dir.0.join("project");
    prepare_run_root(&project, Flavour::Original, &other, "mymod", None).unwrap();
    let root = prepare_run_root(&project, Flavour::Original, &base, "mymod", None).unwrap();
    assert!(
        resolves_to(&root.path.join("id1"), &base.id1),
        "wrongly targeted, repaired"
    );
    fs::remove_dir_all(&base.path).unwrap();
    let again = install(&dir.0, "quake", false);
    assert!(prepare_run_root(&project, Flavour::Original, &again, "mymod", None).is_ok());
    assert!(
        resolves_to(&root.path.join("id1"), &again.id1),
        "broken, repaired"
    );

    let real = project.join("build/run/original/id1");
    fs::remove_file(&real)
        .or_else(|_| fs::remove_dir(&real))
        .unwrap();
    fs::create_dir_all(real.join("kept")).unwrap();
    let refused = prepare_run_root(&project, Flavour::Original, &again, "mymod", None);
    assert!(matches!(refused, Err(RunRootError::Link(_))));
    // The link's own error is the cause, for a caller that walks the chain.
    assert!(
        refused
            .as_ref()
            .is_err_and(|error| std::error::Error::source(error).is_some())
    );
    assert!(real.join("kept").is_dir(), "a real folder is never removed");
    for bad in ["", ".", "..", "a/b", "c:d", "e\"f"] {
        assert!(
            matches!(
                prepare_run_root(&project, Flavour::Original, &again, bad, None),
                Err(RunRootError::BadModName(_))
            ),
            "{bad:?}"
        );
    }
    // spec PRJ-3.11: a mod named as the game's own folder is refused with what to change.
    for base in ["id1", "ID1"] {
        let refused =
            prepare_run_root(&project, Flavour::Original, &again, base, None).unwrap_err();
        assert!(
            matches!(
                refused,
                RunRootError::ModIsBaseGame {
                    base_game: "id1",
                    ..
                }
            ),
            "{refused:?}"
        );
        assert!(refused.to_string().contains("[project] mod"), "{refused}");
    }
}

// ADR-0008: the host is launched with -basedir, -game when there is a mod, -kpf when passed,
// then -bridge, the extra words and the map
#[test]
fn the_host_command_line() {
    let spec = LaunchSpec {
        host: PathBuf::from("/app/quakec-engine"),
        run_root: RunRoot {
            path: PathBuf::from("/p/build/run/rerelease"),
            game: Some("mymod".to_owned()),
            base: None,
            kpf: Some(PathBuf::from("/q/QuakeEX.kpf")),
        },
        map: Some("e1m1".to_owned()),
        socket: PathBuf::from("/tmp/b.sock"),
        extra: vec!["--nosound".to_owned()],
    };
    let command = spec.command();
    let args: Vec<String> = command
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(command.get_program(), "/app/quakec-engine");
    assert_eq!(
        args,
        [
            "-basedir",
            "/p/build/run/rerelease",
            "-game",
            "mymod",
            "-kpf",
            "/q/QuakeEX.kpf",
            "-bridge",
            "/tmp/b.sock",
            "--nosound",
            "e1m1"
        ]
    );
    let plain = LaunchSpec {
        run_root: RunRoot {
            kpf: None,
            ..spec.run_root.clone()
        },
        map: None,
        extra: Vec::new(),
        ..spec
    };
    let args: Vec<String> = plain
        .command()
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(!args.iter().any(|a| a == "-kpf"));
    assert_eq!(args.last().map(String::as_str), Some("/tmp/b.sock"));
    let id1 = LaunchSpec {
        run_root: RunRoot {
            game: None,
            ..plain.run_root.clone()
        },
        ..plain
    };
    let args: Vec<String> = id1
        .command()
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        args,
        [
            "-basedir",
            "/p/build/run/rerelease",
            "-bridge",
            "/tmp/b.sock"
        ]
    );
}

// spec PRJ-2.14, FS-1.11: a mod built on an add-on is launched with a -game for the add-on
// before the mod's, so the mod is searched first; with no mod played the add-on is not named
#[test]
fn the_host_command_line_names_the_add_on_before_the_mod() {
    let run_root = RunRoot {
        path: PathBuf::from("/p/build/run/rerelease"),
        game: Some("mymod".to_owned()),
        base: Some(BuiltOn::Game("mg3".to_owned())),
        kpf: None,
    };
    assert_eq!(run_root.game_words(), ["-game", "mg3", "-game", "mymod"]);
    let spec = LaunchSpec {
        host: PathBuf::from("/app/quakec-engine"),
        run_root: run_root.clone(),
        map: None,
        socket: PathBuf::from("/tmp/b.sock"),
        extra: Vec::new(),
    };
    assert_eq!(
        spec.game_words(),
        [
            "-basedir",
            "/p/build/run/rerelease",
            "-game",
            "mg3",
            "-game",
            "mymod"
        ]
    );
    let no_mod = RunRoot {
        game: None,
        ..run_root
    };
    assert!(no_mod.game_words().is_empty());
}

// spec H2-8.8, H2-8.9: Hexen II reads one -game, so a mod built on the mission pack is launched
// with -portals and the mod's -game, the mod searched first
#[test]
fn a_hexen2_mod_on_the_mission_pack_is_launched_with_portals() {
    let dir = TempDir::new("portals");
    let mut base = install(&dir.0, "hexen2", false);
    let portals = base.path.join("Portals");
    fs::create_dir_all(&portals).unwrap();
    fs::write(portals.join("pak3.pak"), b"PACK").unwrap();
    base.game_dirs.push(GameDir {
        name: "Portals".to_owned(),
        path: portals.clone(),
        pak0: Some(portals.join("pak3.pak")),
    });
    let project = dir.0.join("project");
    let root = prepare_run_root(
        &project,
        Flavour::Hexen2,
        &base,
        "myportals",
        Some("portals"),
    )
    .unwrap();
    assert_eq!(root.base, Some(BuiltOn::MissionPack("Portals".to_owned())));
    assert_eq!(root.game_words(), ["-portals", "-game", "myportals"]);
    assert!(resolves_to(&root.path.join("Portals"), &portals));
}

// spec H2-8.12: a Hexen II project built on a folder of the install other than the mission
// pack is refused before its run root is made, naming the folder
#[test]
fn a_hexen2_mod_on_another_add_on_is_refused() {
    let dir = TempDir::new("h2-siege");
    let mut base = install(&dir.0, "hexen2", false);
    let siege = base.path.join("siege");
    fs::create_dir_all(&siege).unwrap();
    fs::write(siege.join("pak0.pak"), b"PACK").unwrap();
    base.game_dirs.push(GameDir {
        name: "siege".to_owned(),
        path: siege.clone(),
        pak0: Some(siege.join("pak0.pak")),
    });
    let project = dir.0.join("project");
    let error =
        prepare_run_root(&project, Flavour::Hexen2, &base, "mymod", Some("siege")).unwrap_err();
    assert!(
        matches!(&error, RunRootError::Hexen2Base(name) if name == "siege"),
        "{error:?}"
    );
    assert!(
        error.to_string().contains("only on the mission pack"),
        "{error}"
    );
    assert!(!project.join("build/run").exists(), "no run root is made");
}

// spec PRJ-2.14: the run root of a project built on an add-on links the install's directory
// of it, found whatever its case and linked under its name on disk, beside id1 and the mod;
// an add-on the install lacks, or one of the mod's own name, is refused
#[test]
fn a_run_root_links_the_add_on_the_mod_is_built_on() {
    let dir = TempDir::new("addon");
    let mut base = install(&dir.0, "rerelease", true);
    let addon = base.path.join("MG3");
    fs::create_dir_all(&addon).unwrap();
    fs::write(addon.join("pak0.pak"), b"PACK").unwrap();
    base.game_dirs.push(GameDir {
        name: "MG3".to_owned(),
        path: addon.clone(),
        pak0: Some(addon.join("pak0.pak")),
    });
    let project = dir.0.join("project");
    let root = prepare_run_root(&project, Flavour::Rerelease, &base, "mymod", Some("mg3")).unwrap();
    assert_eq!(root.base.as_ref().map(BuiltOn::name), Some("MG3"));
    assert_eq!(root.game.as_deref(), Some("mymod"));
    assert!(resolves_to(&root.path.join("MG3"), &addon));
    assert!(resolves_to(&root.path.join("id1"), &base.id1));
    assert!(resolves_to(
        &root.path.join("mymod"),
        &project.join("build/mymod")
    ));
    let in_addon: Vec<_> = fs::read_dir(&addon).unwrap().collect();
    assert_eq!(in_addon.len(), 1, "only pak0.pak, as it was");

    let none = prepare_run_root(&project, Flavour::Rerelease, &base, "mymod", None).unwrap();
    assert_eq!(none.base, None);

    let missing =
        prepare_run_root(&project, Flavour::Rerelease, &base, "mymod", Some("rogue")).unwrap_err();
    assert!(
        matches!(&missing, RunRootError::NoBase { base: name, install }
            if name == "rogue" && *install == base.path),
        "{missing:?}"
    );
    assert_eq!(
        missing.to_string(),
        format!(
            "the project is built on \"rogue\", and {} has no add-on rogue",
            base.path.display()
        )
    );
    let same = prepare_run_root(&project, Flavour::Rerelease, &base, "Mg3", Some("mg3"));
    assert!(matches!(&same, Err(RunRootError::ModIsBase(name)) if name == "Mg3"));
    assert_eq!(
        same.unwrap_err().to_string(),
        "the mod's folder \"Mg3\" has the name of the add-on the project is built on"
    );
    // spec PRJ-3.17: the same folder with no add-on named would hide the install's.
    let hidden = prepare_run_root(&project, Flavour::Rerelease, &base, "Mg3", None);
    assert!(
        matches!(&hidden, Err(RunRootError::ModIsInstallFolder { folder, .. }) if folder == "MG3"),
        "{hidden:?}"
    );
}

// P3-06: the host comes from the path the user set, else from beside the app; a missing one
// is an error, never a download
#[test]
fn the_host_is_found_beside_the_app() {
    let dir = TempDir::new("locate");
    let app = dir.0.join("QuakeC Studio");
    let host = dir
        .0
        .join(format!("quakec-engine{}", std::env::consts::EXE_SUFFIX));
    assert!(matches!(
        locate_host(None, &app),
        Err(LaunchError::NotFound(path)) if path == host
    ));
    fs::write(&host, b"").unwrap();
    assert_eq!(locate_host(None, &app).unwrap(), host);
    let configured = dir.0.join("elsewhere");
    assert!(locate_host(Some(&configured), &app).is_err());
    fs::write(&configured, b"").unwrap();
    assert_eq!(locate_host(Some(&configured), &app).unwrap(), configured);
}

// P4-18: the macOS package links to the app's tools from /usr/local/bin; run through that
// link, a tool still finds the host beside its real executable
#[cfg(unix)]
#[test]
fn the_host_is_found_beside_the_app_a_link_names() {
    let dir = TempDir::new("locate-link");
    let bundle = dir.0.join("MacOS");
    let bin = dir.0.join("bin");
    fs::create_dir_all(&bundle).unwrap();
    fs::create_dir_all(&bin).unwrap();
    let app = bundle.join("quakec-ide");
    fs::write(&app, b"").unwrap();
    let host = bundle.join("quakec-engine");
    fs::write(&host, b"").unwrap();
    let link = bin.join("quakec-ide");
    std::os::unix::fs::symlink(&app, &link).unwrap();
    assert_eq!(
        locate_host(None, &link).unwrap(),
        fs::canonicalize(&host).unwrap()
    );
}

/// A host that offers `pause`, `step`, `breakpoint/clear` and `evaluate` and sends an event
/// before each answer.
struct Fake;

impl Host for Fake {
    fn info(&self) -> HostInfo {
        HostInfo {
            name: "fake".to_owned(),
            version: "0".to_owned(),
            engine: "test".to_owned(),
        }
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::of([
            "pause",
            "step",
            "breakpoint/clear",
            "evaluate",
            "field/set",
            "window/place",
        ])
    }

    fn call(&mut self, _id: &Id, method: &str, params: &Value) -> Answer {
        // BRIDGE-4.4: `field/set` says when it applies, here only for the edit the test sends.
        let set =
            json!({ "edict": 5, "field": "health", "value": { "type": "float", "value": 50.0 } });
        if method == "field/set" && *params == set {
            return Answer::Now(Ok(json!({ "applied": "on_resume" })));
        }
        Answer::Now(Ok(json!({ "method": method, "params": params })))
    }

    fn shutdown(&mut self) {}
}

static SOCKETS: AtomicUsize = AtomicUsize::new(0);

fn socket_path() -> PathBuf {
    let name = format!(
        "qs-engine-{}-{}",
        std::process::id(),
        SOCKETS.fetch_add(1, Ordering::Relaxed)
    );
    if cfg!(windows) {
        PathBuf::from(format!(r"\\.\pipe\{name}"))
    } else {
        std::env::temp_dir().join(format!("{name}.sock"))
    }
}

/// Serves the fake host at `path` to one client, writing a `console/line` event before each
/// response.
fn serve(path: &Path) {
    let name = path.as_os_str().to_fs_name::<GenericFilePath>().unwrap();
    let listener = ListenerOptions::new()
        .name(name)
        .try_overwrite(true)
        .create_sync()
        .unwrap();
    std::thread::spawn(move || {
        let stream = listener.accept().unwrap();
        let mut reader = BufReader::new(&stream);
        let mut session = Session::new();
        let mut host = Fake;
        while let Ok(Some(content)) = read_frame(&mut reader) {
            let Ok(message) = Message::parse(&content) else {
                return;
            };
            let event = qs_bridge::event("console/line", json!({ "text": "hi", "level": "print" }));
            let reply = session.handle(&mut host, message);
            let mut out = &stream;
            if session.is_initialized() {
                write_frame(&mut out, &event.to_bytes()).unwrap();
            }
            if let Some(response) = reply.response {
                write_frame(&mut out, &response.to_bytes()).unwrap();
            }
            out.flush().unwrap();
        }
    });
}

// BRIDGE-2.1, BRIDGE-2.24: the client initializes, then sends a command the host offers and
// refuses, unsent, one it does not; a host's error comes back with its code
#[test]
fn the_client_speaks_the_bridge() {
    let path = socket_path();
    serve(&path);
    let mut client = Client::connect(&path, 100, Duration::from_millis(10)).unwrap();
    let answer = client.initialize("tests").unwrap();
    assert_eq!(answer["host"]["name"], "fake");
    assert!(client.offers("pause") && client.offers("inspect"));
    assert!(!client.offers("screenshot"));
    let paused = client.pause().unwrap();
    assert_eq!(paused["method"], "pause");
    let stepped = client.step(StepKind::Frame).unwrap();
    assert_eq!(stepped["params"]["kind"], "frame");
    let cleared = client.clear_breakpoint(BreakpointId::new(4)).unwrap();
    assert_eq!(cleared["params"], json!({ "id": 4 }));
    assert_eq!(BreakpointId::new(4).to_string(), "4");
    let set = client
        .set_field(
            qc_edict::EdictNumber::new(5),
            "health",
            &json!({ "type": "float", "value": 50.0 }),
        )
        .unwrap();
    assert_eq!(set, crate::Applied::OnResume);
    // An answer that says neither is no answer to field/set.
    let unsaid = client.set_field(
        qc_edict::EdictNumber::new(6),
        "health",
        &json!({ "type": "float", "value": 50.0 }),
    );
    assert!(
        matches!(unsaid, Err(ClientError::Unreadable("field/set"))),
        "{unsaid:?}"
    );
    let evaluated = client.evaluate("self.health").unwrap();
    assert_eq!(evaluated["params"], json!({ "expression": "self.health" }));
    let inspected = client
        .inspect(InspectWhat::Edict(qc_edict::EdictNumber::new(3)))
        .unwrap();
    assert_eq!(inspected["params"], json!({ "what": "edict", "edict": 3 }));
    assert!(matches!(
        client.screenshot(None),
        Err(ClientError::Unsupported(method)) if method == "screenshot"
    ));
    // BRIDGE-4.10: window/place sends the frame and whether it stays above.
    let placed = client
        .place_window(WindowPlacement {
            x: 1290.0,
            y: 25.0,
            width: 800.0,
            height: 528.0,
            above: false,
        })
        .unwrap();
    assert_eq!(
        placed["params"],
        json!({ "x": 1290.0, "y": 25.0, "width": 800.0, "height": 528.0, "above": false })
    );
    // Each answer, initialize's too, came after an event, kept in order.
    let events = client.take_events();
    assert_eq!(events.len(), 9);
    assert!(events.iter().all(|e| e.method == "console/line"));
    // The host answers a step with bad parameters with -32602 (BRIDGE-4.2).
    let bad = client.request("step", json!({ "kind": "sideways" }));
    assert!(matches!(
        bad,
        Err(ClientError::Rpc {
            code: ErrorCode::InvalidParams,
            ..
        })
    ));
    let waited = client
        .wait_event("console/line", Duration::from_secs(5))
        .unwrap();
    assert_eq!(waited.params["text"], "hi");
}

// BRIDGE-1.1: a client cannot connect where no host listens, and a closed host is an error
#[test]
fn a_missing_or_closed_host_is_an_error() {
    let path = socket_path();
    assert!(matches!(
        Client::connect(&path, 2, Duration::from_millis(1)),
        Err(ClientError::Io(_))
    ));
    let (read, write) = (std::io::empty(), std::io::sink());
    let mut client = Client::over(read, write);
    assert!(matches!(
        client.initialize("tests"),
        Err(ClientError::Closed)
    ));
}

// spec BRIDGE-7.1: every code is read back as itself, so a host's refusal with any of them is
// an error for the command that was refused, and the connection stays open
#[test]
fn a_refusal_with_any_code_keeps_the_connection() {
    let mut frames = Vec::new();
    let refused = Message::Response {
        id: Some(Id::Number(1)),
        outcome: Err(qs_bridge::RpcError::new(
            ErrorCode::StoppedInFrame,
            "a frame is stopped at a statement",
        )),
    };
    write_frame(&mut frames, &refused.to_bytes()).unwrap();
    let line = event("console/line", json!({ "text": "after", "level": "print" }));
    write_frame(&mut frames, &line.to_bytes()).unwrap();
    let mut client = Client::over(std::io::Cursor::new(frames), std::io::sink());
    assert!(matches!(
        client.initialize("tests"),
        Err(ClientError::Rpc {
            code: ErrorCode::StoppedInFrame,
            ..
        })
    ));
    let waited = client
        .wait_event("console/line", Duration::from_secs(5))
        .unwrap();
    assert_eq!(waited.params["text"], "after");
}

/// A host that sends `console/line` events without end and answers nothing.
struct Chatty {
    frame: Vec<u8>,
    at: usize,
}

impl Chatty {
    fn new() -> Self {
        let mut frame = Vec::new();
        let line = event(
            "console/line",
            json!({ "text": "x", "level": "print", "time": 0 }),
        );
        write_frame(&mut frame, &line.to_bytes()).unwrap();
        Self { frame, at: 0 }
    }
}

impl std::io::Read for Chatty {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        for byte in buf.iter_mut() {
            *byte = self.frame[self.at];
            self.at = self
                .at
                .wrapping_add(1)
                .checked_rem(self.frame.len())
                .unwrap();
        }
        Ok(buf.len())
    }
}

// spec BRIDGE-3.1: the host's events between two answers do not stretch a wait; an event that
// never comes times out however many others do
#[test]
fn a_wait_ends_on_time_while_other_events_come() {
    let mut client = Client::over(Chatty::new(), std::io::sink());
    let waited = client.wait_event("map/loaded", Duration::from_millis(50));
    assert!(matches!(waited, Err(ClientError::Timeout)), "{waited:?}");
}

// spec BRIDGE-3.1: a wait for one event keeps every other event that came before it, in order
#[test]
fn a_wait_keeps_the_events_before_the_one_it_waits_for() {
    // Whether the reader thread has read any of the host's events when a wait ends is the
    // scheduler's to say, so the events kept are counted from a host that sends them in a
    // known order and then the one waited for.
    let mut frames = Vec::new();
    for text in ["a", "b", "c"] {
        let line = event(
            "console/line",
            json!({ "text": text, "level": "print", "time": 0 }),
        );
        write_frame(&mut frames, &line.to_bytes()).unwrap();
    }
    let loaded = event("map/loaded", json!({ "map": "start", "entities": 1 }));
    write_frame(&mut frames, &loaded.to_bytes()).unwrap();
    let mut client = Client::over(std::io::Cursor::new(frames), std::io::sink());
    let waited = client
        .wait_event("map/loaded", Duration::from_secs(5))
        .unwrap();
    assert_eq!(waited.params["map"], "start");
    let kept: Vec<Value> = client
        .take_events()
        .into_iter()
        .map(|event| event.params["text"].clone())
        .collect();
    assert_eq!(kept, [json!("a"), json!("b"), json!("c")]);
}

/// A host's frames, read to their end, then a flag set that says so.
struct ReadThrough {
    frames: std::io::Cursor<Vec<u8>>,
    done: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl std::io::Read for ReadThrough {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.frames.read(buf)?;
        if read == 0 {
            self.done.store(true, Ordering::SeqCst);
        }
        Ok(read)
    }
}

/// The events a client reads from `frames`, all read before it takes any.
fn read_through(messages: &[Message]) -> Vec<(String, Value)> {
    let mut frames = Vec::new();
    for message in messages {
        write_frame(&mut frames, &message.to_bytes()).unwrap();
    }
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let read = ReadThrough {
        frames: std::io::Cursor::new(frames),
        done: done.clone(),
    };
    let mut client = Client::over(read, std::io::sink());
    while !done.load(Ordering::SeqCst) {
        std::thread::yield_now();
    }
    client
        .take_events()
        .into_iter()
        .map(|event| (event.method, event.params))
        .collect()
}

// spec BRIDGE-3.9: an edict's unread changes merge into one, the later value and time taken,
// until the edict is spawned or removed; the other events keep their order
#[test]
fn an_edicts_unread_changes_merge_into_one() {
    // As the host sends them: `event.edict.changed.json`'s array of a name and a value each.
    let listed = |fields: &[(&str, u32)]| -> Value {
        fields
            .iter()
            .map(|(name, value)| {
                json!({ "name": name, "value": { "type": "float", "value": value } })
            })
            .collect()
    };
    let changed = |edict: u32, fields: &[(&str, u32)], time: u32| {
        event(
            "edict/changed",
            json!({ "edict": edict, "fields": listed(fields), "time": time }),
        )
    };
    let events = read_through(&[
        changed(1, &[("health", 100), ("frags", 0)], 0),
        changed(2, &[("health", 50)], 0),
        changed(1, &[("health", 90), ("armorvalue", 5)], 1),
        event("edict/removed", json!({ "edict": 1, "time": 1 })),
        changed(1, &[("health", 30)], 2),
        event(
            "console/line",
            json!({ "text": "x", "level": "print", "time": 2 }),
        ),
        changed(1, &[("frags", 1)], 3),
    ]);
    let fields = |n: usize| {
        (
            events[n].0.as_str(),
            events[n].1["edict"].clone(),
            events[n].1["fields"].clone(),
        )
    };
    assert_eq!(events.len(), 5, "{events:?}");
    assert_eq!(
        fields(0),
        (
            "edict/changed",
            json!(1),
            listed(&[("health", 90), ("frags", 0), ("armorvalue", 5)])
        )
    );
    assert_eq!(events[0].1["time"], 1);
    assert_eq!(
        fields(1),
        ("edict/changed", json!(2), listed(&[("health", 50)]))
    );
    assert_eq!(events[2].0, "edict/removed");
    assert_eq!(
        fields(3),
        (
            "edict/changed",
            json!(1),
            listed(&[("health", 30), ("frags", 1)])
        )
    );
    assert_eq!(events[3].1["time"], 3);
    assert_eq!(events[4].0, "console/line");
}

// spec BRIDGE-3.9: a client that is not read holds no more than its last console lines and one
// change for each edict, however long the host sends
#[test]
fn an_unread_client_holds_a_bounded_number_of_events() {
    let mut messages = Vec::new();
    for n in 0..3000_u32 {
        messages.push(event(
            "edict/changed",
            json!({ "edict": n % 3, "fields": [{ "name": "frame", "value": n }], "time": n }),
        ));
        messages.push(event(
            "console/line",
            json!({ "text": n.to_string(), "level": "print", "time": n }),
        ));
    }
    let events = read_through(&messages);
    let lines: Vec<&Value> = events
        .iter()
        .filter(|(method, _)| method == "console/line")
        .map(|(_, params)| &params["text"])
        .collect();
    assert!(
        (1000..=2000).contains(&lines.len()),
        "{} lines kept",
        lines.len()
    );
    assert_eq!(lines.last(), Some(&&json!("2999")), "the last are kept");
    let changes: Vec<&Value> = events
        .iter()
        .filter(|(method, _)| method == "edict/changed")
        .map(|(_, params)| &params["fields"][0]["value"])
        .collect();
    assert_eq!(changes, [&json!(2997), &json!(2998), &json!(2999)]);
}

// spec BRIDGE-3.1: polling takes the events already read without waiting for more, and a
// closed connection is an error once every event before it is taken
#[test]
fn polling_takes_the_events_without_waiting() {
    let mut chatty = Client::over(Chatty::new(), std::io::sink());
    let start = std::time::Instant::now();
    let mut seen = 0;
    while seen == 0 && start.elapsed() < Duration::from_secs(5) {
        seen = chatty.poll_events().unwrap().len();
    }
    assert!(seen > 0, "the reader thread's events arrive");
    let mut client = Client::over(std::io::empty(), std::io::sink());
    let mut result = client.poll_events();
    while matches!(&result, Ok(events) if events.is_empty()) {
        result = client.poll_events();
    }
    assert!(matches!(result, Err(ClientError::Closed)), "{result:?}");
}

// No spec statement: ADR-0028: a host in the client's own process, on its thread, answers only
// when the client pumps it, so a pumped client's requests are answered and an unpumped host's
// are not
#[test]
fn a_pumped_client_lets_a_host_on_its_own_thread_answer() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::mpsc::{TryRecvError, channel};

    let (host_reads, client_writes) = std::io::pipe().unwrap();
    let (client_reads, host_writes) = std::io::pipe().unwrap();
    // The host's reader thread hands it frames, as the preview host's does; the host itself
    // runs only inside the pump.
    let (sender, frames) = channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(host_reads);
        while let Ok(Some(content)) = read_frame(&mut reader) {
            if sender.send(content).is_err() {
                return;
            }
        }
    });
    let pumps = Rc::new(RefCell::new(0_u32));
    let counted = Rc::clone(&pumps);
    let mut host = Fake;
    let mut session = Session::new();
    let mut out = host_writes;
    let pump = move || {
        *counted.borrow_mut() += 1;
        loop {
            match frames.try_recv() {
                Ok(content) => {
                    let message = Message::parse(&content).unwrap();
                    if let Some(response) = session.handle(&mut host, message).response {
                        write_frame(&mut out, &response.to_bytes()).unwrap();
                        out.flush().unwrap();
                    }
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return,
            }
        }
    };
    let mut client = Client::over(client_reads, client_writes).pumped(Box::new(pump));
    let info = client.initialize("tests").unwrap();
    assert_eq!(info["host"]["name"], "fake");
    let answer = client
        .request("evaluate", json!({ "expression": "1" }))
        .unwrap();
    assert_eq!(answer["method"], "evaluate");
    assert!(*pumps.borrow() >= 2, "each wait pumped the host");
}

// spec BRIDGE-3.4: a host that stops before its bridge connects is reported with the error it
// printed, not only its exit status; one that printed nothing, with its status
#[cfg(unix)]
#[test]
fn a_host_that_stops_as_it_starts_says_why() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = std::env::temp_dir().join(format!("qs-engine-exits-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let launch = |name: &str, script: &str| {
        let host = dir.join(name);
        fs::write(&host, script).unwrap();
        fs::set_permissions(&host, fs::Permissions::from_mode(0o755)).unwrap();
        let spec = LaunchSpec {
            host,
            run_root: RunRoot {
                path: dir.clone(),
                game: None,
                base: None,
                kpf: None,
            },
            map: None,
            socket: dir.join(format!("{name}.sock")),
            extra: Vec::new(),
        };
        spec.launch("test")
            .err()
            .map_or_else(|| format!("{name} connected"), |error| error.to_string())
    };
    let said = launch(
        "says",
        "#!/bin/sh\necho 'loading' >&2\n\
         echo 'quakec-engine: a spawn function failed: worldspawn exploded, in worldspawn at \
         world.qc:3' >&2\nexit 1\n",
    );
    assert_eq!(
        said,
        "the preview host stopped as it started: a spawn function failed: worldspawn exploded, \
         in worldspawn at world.qc:3"
    );
    // The last line said wins, prefixed or not, and bytes that are not UTF-8 neither stop the
    // relay nor the host.
    let panicked = launch(
        "panics",
        "#!/bin/sh\necho 'quakec-engine: logging is off: no home' >&2\n\
         printf 'caf\\351\\n' >&2\necho \"thread 'main' panicked at load.rs\" >&2\nexit 101\n",
    );
    assert_eq!(
        panicked,
        "the preview host stopped as it started: thread 'main' panicked at load.rs"
    );
    let silent = launch("silent", "#!/bin/sh\nexit 1\n");
    assert!(
        silent.starts_with("the preview host stopped as it started: exit status: 1"),
        "{silent}"
    );
}

// spec CLIENT-12.4: a host whose bridge closed on `initialize` is reported as one that stopped as
// it started, whose error output then says why
#[cfg(unix)]
#[test]
fn a_host_that_closed_its_bridge_has_stopped() {
    use crate::launch::stopped;

    let mut child = std::process::Command::new("/bin/sh")
        .args(["-c", "exit 3"])
        .spawn()
        .unwrap();
    let stopped = stopped(&mut child);
    assert!(
        matches!(&stopped, Some(LaunchError::Exited { status, said: None }) if status.code() == Some(3)),
        "{stopped:?}"
    );
}

/// A connection's read side fed by the test, frame by frame; it ends when the sender drops.
struct Fed(std::sync::mpsc::Receiver<Vec<u8>>, Vec<u8>);

impl std::io::Read for Fed {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.1.is_empty() {
            match self.0.recv() {
                Ok(bytes) => self.1 = bytes,
                Err(_) => return Ok(0),
            }
        }
        let n = buf.len().min(self.1.len());
        buf[..n].copy_from_slice(&self.1[..n]);
        self.1.drain(..n);
        Ok(n)
    }
}

// spec BRIDGE-7.1: a request the host does not answer in time is a timeout, and until its
// answer comes no other request is sent or waited for; once it comes the host answers again
#[test]
fn a_host_that_does_not_answer_is_not_waited_for_again() {
    let (feed, fed) = std::sync::mpsc::channel();
    let written = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    struct Sink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
    impl std::io::Write for Sink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .map_err(|_| std::io::Error::other("poisoned"))?
                .extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut client = Client::over(Fed(fed, Vec::new()), Sink(written.clone()));
    client.answer_within(Duration::ZERO);
    assert!(client.is_answering());
    assert!(matches!(client.shutdown(), Err(ClientError::Timeout)));
    assert!(!client.is_answering());
    let sent = written.lock().unwrap().len();
    assert!(matches!(client.shutdown(), Err(ClientError::NotAnswering)));
    assert_eq!(written.lock().unwrap().len(), sent, "nothing more was sent");
    assert_eq!(
        ClientError::NotAnswering.to_string(),
        "the preview host is not answering: it has not answered an earlier command"
    );
    // The late answer to the first request.
    let late = Message::Response {
        id: Some(Id::Number(1)),
        outcome: Ok(json!({})),
    };
    let mut frame = Vec::new();
    qs_bridge::write_frame(&mut frame, &late.to_bytes()).unwrap();
    feed.send(frame).unwrap();
    for _ in 0..1_000_000 {
        client.poll_events().unwrap();
        if client.is_answering() {
            break;
        }
        std::thread::yield_now();
    }
    assert!(client.is_answering(), "the late answer was read");
}

// spec PRJ-3.17: a mod named like another folder of the install, in any letter case, is refused
// with the folder's name, and `base` is suggested for a game directory; the install's folder
// that holds the project is the mod played, not refused
#[test]
fn a_mod_named_like_an_install_folder_is_refused() {
    let dir = TempDir::new("install-folder");
    let mut base = install(&dir.0, "quake", false);
    let hipnotic = base.path.join("hipnotic");
    fs::create_dir_all(&hipnotic).unwrap();
    fs::write(hipnotic.join("pak0.pak"), b"PACK").unwrap();
    base.game_dirs.push(GameDir {
        name: "hipnotic".to_owned(),
        path: hipnotic.clone(),
        pak0: Some(hipnotic.join("pak0.pak")),
    });
    fs::create_dir_all(base.path.join("qw")).unwrap();
    let project = dir.0.join("project");
    let refused =
        prepare_run_root(&project, Flavour::Original, &base, "HIPNOTIC", None).unwrap_err();
    assert!(
        matches!(
            &refused,
            RunRootError::ModIsInstallFolder { folder, buildable: Buildable::Yes, .. }
                if folder == "hipnotic"
        ),
        "{refused:?}"
    );
    assert!(
        refused.to_string().contains("base = \"hipnotic\""),
        "{refused}"
    );
    let refused = prepare_run_root(&project, Flavour::Original, &base, "qw", None).unwrap_err();
    assert!(
        matches!(
            &refused,
            RunRootError::ModIsInstallFolder {
                buildable: Buildable::No,
                ..
            }
        ),
        "{refused:?}"
    );
    assert!(!refused.to_string().contains("base ="), "{refused}");
    // A mod kept in the install's own folder of its name plays.
    let kept = base.path.join("mymod");
    fs::create_dir_all(&kept).unwrap();
    assert!(prepare_run_root(&kept, Flavour::Original, &base, "mymod", None).is_ok());
    assert!(prepare_run_root(&project, Flavour::Original, &base, "other", None).is_ok());
}
