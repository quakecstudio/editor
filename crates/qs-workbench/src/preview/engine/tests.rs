// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::io::{BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use interprocess::local_socket::traits::Listener as _;
use interprocess::local_socket::{GenericFilePath, ListenerOptions, ToFsName as _};
use qc_project::MemoryLoader;
use qs_bridge::{
    Answer, Capabilities, Host, HostInfo, Id, Message, Session, read_frame, write_frame,
};
use qs_commands::{Registry, Session as Commands};
use qs_engine::Client;
use serde_json::{Value, json};

use super::{
    BotSkillParam, ENGINE_CONSOLE, ENGINE_INSPECT, ENGINE_SCREENSHOT, EngineInspectParams,
    GAME_ACT, GAME_ADD_BOT, GAME_CHECKPOINT, GAME_FIND_EXIT, GAME_GOTO, GAME_REMOVE_BOT,
    GAME_RESTORE, GAME_STATE, GameAddBotParams, GameRemoveBotParams, Inspected, NO_ROOM_REMEDY,
    ShotSize, console_output, next_screenshot_path, register_engine, screenshot_to,
};
use crate::ids::Edict;
use crate::preview::{HasPreview, Preview, PreviewConfig, PreviewError, register_preview};
use crate::search::{REPLACE_RANGE, register_search};
use crate::{Config, HasWorkbench, Workbench};

/// The eight bytes a PNG starts with, in base64.
const PNG_BASE64: &str = "iVBORw0KGgo=";

/// A host that answers `inspect` with its parameters and `screenshot` with a PNG's signature,
/// and after answering `console` prints two lines, or none for `quiet`.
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
        Capabilities::of(["inspect", "console", "screenshot"])
    }

    fn call(&mut self, _id: &Id, method: &str, params: &Value) -> Answer {
        Answer::Now(Ok(match method {
            "screenshot" => json!({
                "png": PNG_BASE64,
                "width": params.get("width").cloned().unwrap_or_else(|| json!(1280)),
                "height": params.get("height").cloned().unwrap_or_else(|| json!(800)),
            }),
            _ => params.clone(),
        }))
    }

    fn shutdown(&mut self) {}
}

static SOCKETS: AtomicUsize = AtomicUsize::new(0);

/// A client of the fake host, initialized.
fn client() -> Client {
    let name = format!(
        "qs-workbench-engine-{}-{}",
        std::process::id(),
        SOCKETS.fetch_add(1, Ordering::Relaxed)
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
    std::thread::spawn(move || {
        let stream = listener.accept().unwrap();
        let mut reader = BufReader::new(&stream);
        let mut session = Session::new();
        let mut host = Fake;
        let line = |text: &str| {
            qs_bridge::event("console/line", json!({ "text": text, "level": "print" })).to_bytes()
        };
        while let Ok(Some(content)) = read_frame(&mut reader) {
            let Ok(message) = Message::parse(&content) else {
                return;
            };
            let console = match &message {
                Message::Request { method, params, .. } if method == "console" => params
                    .get("command")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                _ => None,
            };
            let reply = session.handle(&mut host, message);
            let mut out = &stream;
            if let Some(response) = reply.response {
                write_frame(&mut out, &response.to_bytes()).unwrap();
            }
            if let Some(command) = console.filter(|c| c != "quiet") {
                write_frame(&mut out, &line(&format!("] {command}"))).unwrap();
                write_frame(&mut out, &line("Unknown command")).unwrap();
            }
            out.flush().unwrap();
        }
    });
    let mut client = Client::connect(&path, 100, Duration::from_millis(10)).unwrap();
    client.initialize("tests").unwrap();
    client
}

// No spec statement: P4-03, engine.inspect reads entities, globals, the stack and one edict as
// the bridge asks for them; an edict to read is needed for edict
#[test]
fn inspect_asks_the_bridge() {
    let mut client = client();
    let ask = |what, edict| EngineInspectParams { what, edict };
    let mut answer = |what, edict| (ask(what, edict)).inspect(&mut client).unwrap();
    assert_eq!(
        answer(Inspected::Entities, None),
        json!({ "what": "entities" })
    );
    assert_eq!(
        answer(Inspected::Globals, Some(Edict::new(4))),
        json!({ "what": "globals" })
    );
    assert_eq!(answer(Inspected::Stack, None), json!({ "what": "stack" }));
    assert_eq!(
        answer(Inspected::Edict, Some(Edict::new(7))),
        json!({ "what": "edict", "edict": 7 })
    );
    assert!(matches!(
        (ask(Inspected::Edict, None)).inspect(&mut client),
        Err(PreviewError::BadValue { field, .. }) if field == "edict"
    ));
}

// No spec statement: P4-03, PRIN-2, engine.console answers the lines a command printed, which
// come after its answer; a command that prints nothing answers no lines
#[test]
fn console_answers_what_the_command_printed() {
    let mut client = client();
    let output = console_output(
        &mut client,
        "frobnicate",
        Duration::from_secs(10),
        Duration::from_secs(1),
    )
    .unwrap();
    assert_eq!(output.lines, ["] frobnicate", "Unknown command"]);
    assert_eq!(
        output.events.len(),
        2,
        "every event is kept for the preview"
    );
    let quiet = console_output(
        &mut client,
        "quiet",
        Duration::from_millis(50),
        Duration::from_millis(50),
    )
    .unwrap();
    assert!(quiet.lines.is_empty(), "{:?}", quiet.lines);
}

// No spec statement: P4-03, engine.screenshot writes the PNG the bridge answers, at the size
// asked, making its folder; the default path is the first free one under build/screenshots
#[test]
fn screenshots_are_written() {
    let mut client = client();
    let dir =
        std::env::temp_dir().join(format!("qs-workbench-engine-shots-{}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    let first = next_screenshot_path(&dir);
    assert_eq!(first, dir.join("build/screenshots/screenshot-1.png"));
    let size = ShotSize {
        width: 320,
        height: 200,
    };
    let shot = screenshot_to(&mut client, &first, Some(size)).unwrap();
    assert_eq!((shot.width, shot.height), (320, 200));
    let bytes = std::fs::read(&first).unwrap();
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "{bytes:?}");
    assert_eq!(
        next_screenshot_path(&dir),
        dir.join("build/screenshots/screenshot-2.png")
    );
    let own = screenshot_to(&mut client, &next_screenshot_path(&dir), None).unwrap();
    assert_eq!((own.width, own.height), (1280, 800));
}

/// A workbench and a preview with no game running.
struct Context {
    workbench: Workbench<MemoryLoader>,
    preview: Preview,
}

impl qs_commands::Preconditions for Context {
    fn is_met(&self, precondition: qs_commands::Precondition) -> bool {
        self.workbench.is_met(precondition) || self.preview.is_met(precondition)
    }
}

impl crate::HasMap for Context {
    type Project = Workbench<MemoryLoader>;
    type Live = Preview;

    fn map_store(&mut self) -> &mut crate::MapStore {
        self.workbench.maps_mut()
    }

    fn map_project(&mut self) -> &mut Workbench<MemoryLoader> {
        &mut self.workbench
    }

    fn live_map(&mut self) -> Option<&mut Preview> {
        Some(&mut self.preview)
    }
}

impl HasWorkbench for Context {
    type Loader = MemoryLoader;

    fn workbench(&mut self) -> &mut Workbench<MemoryLoader> {
        &mut self.workbench
    }
}

impl HasPreview for Context {
    fn workbench_and_preview(&mut self) -> (&mut Workbench<MemoryLoader>, &mut Preview) {
        (&mut self.workbench, &mut self.preview)
    }
}

// spec AGPLAY-1.9, AGPLAY-2.7: game.act and game.state, as every engine command, run through
// the registry and need a running game (P4-03); a screenshot with no path needs a project to
// put it in
#[test]
fn the_engine_commands_need_a_running_game() {
    let mut registry = Registry::new();
    register_engine(&mut registry).unwrap();
    let context = Context {
        workbench: Workbench::new(MemoryLoader::new(), Config::default()),
        preview: Preview::new(PreviewConfig {
            host: None,
            app: Path::new("/nowhere/app").to_path_buf(),
            game: None,
            hexen2_game: None,
            extra: Vec::new(),
        }),
    };
    let mut session = Commands::new(context, registry);
    for (id, params) in [
        (ENGINE_INSPECT, json!({ "what": "entities" })),
        (ENGINE_CONSOLE, json!({ "command": "god" })),
        (ENGINE_SCREENSHOT, json!({ "path": "/tmp/x.png" })),
        (GAME_ADD_BOT, json!({ "skill": "hard", "name": "Moss" })),
        (GAME_REMOVE_BOT, json!({})),
        (GAME_ACT, json!({ "buttons": ["forward"], "frames": 10 })),
        (GAME_STATE, json!({ "radius": 512 })),
        (GAME_CHECKPOINT, json!({ "name": "a" })),
        (GAME_RESTORE, json!({ "name": "a" })),
        (GAME_GOTO, json!({ "point": [0, 0, 0] })),
        (GAME_FIND_EXIT, json!({})),
    ] {
        let error = session.execute(id, params).unwrap_err();
        assert!(
            error
                .to_string()
                .ends_with("needs the game running: press Play (preview.play)"),
            "{id}: {error}"
        );
    }
    assert!(
        session
            .execute(ENGINE_INSPECT, json!({ "what": "nothing" }))
            .is_err()
    );
}

// spec BRIDGE-4.9: with no game running, preview.breakpoint refuses a line where the project's
// program has no statement, as the game would, and adds one where it has, which the next call
// takes away; nothing is written to build it
#[test]
fn a_breakpoint_on_a_line_with_no_statement_is_refused() {
    let mut registry = Registry::new();
    register_preview(&mut registry).unwrap();
    register_search(&mut registry).unwrap();
    let dir = std::env::temp_dir().join(format!("qs-workbench-break-{}", std::process::id()));
    let mut loader = MemoryLoader::new();
    for (name, text) in [
        ("progs.src", "progs.dat\nworld.qc\n"),
        (
            "world.qc",
            "float x;\n\nvoid() worldspawn = {\n\n    x = 1;\n};\n",
        ),
    ] {
        loader.insert(dir.join(name), text.as_bytes().to_vec());
    }
    let mut workbench = Workbench::new(loader, Config::default());
    workbench.open_project(&dir).unwrap();
    let context = Context {
        workbench,
        preview: Preview::new(PreviewConfig {
            host: None,
            app: Path::new("/nowhere/app").to_path_buf(),
            game: None,
            hexen2_game: None,
            extra: Vec::new(),
        }),
    };
    let mut session = Commands::new(context, registry);
    for _ in 0..2 {
        let error = session
            .execute(crate::BREAKPOINT, json!({ "file": "world.qc", "line": 4 }))
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "preview.breakpoint failed: no statement is on line 4 of world.qc, so a breakpoint \
             there would never stop the game"
        );
        assert!(
            session
                .context()
                .preview
                .debugger()
                .breakpoints()
                .is_empty()
        );
    }
    let set = |session: &mut Commands<Context>| {
        session
            .execute(crate::BREAKPOINT, json!({ "file": "world.qc", "line": 5 }))
            .unwrap();
        session.context().preview.debugger().breakpoints().len()
    };
    assert_eq!(set(&mut session), 1);
    assert_eq!(set(&mut session), 0, "the second call takes it away");
    // Once line 4 holds a statement, the program is compiled again and it is taken.
    let blank = "float x;\n\nvoid() worldspawn = {\n".len();
    session
        .execute(
            REPLACE_RANGE,
            json!({ "path": dir.join("world.qc"), "start": blank, "end": blank, "text": "    x = 2;" }),
        )
        .unwrap();
    session
        .execute(crate::BREAKPOINT, json!({ "file": "world.qc", "line": 4 }))
        .unwrap();
    assert_eq!(session.context().preview.debugger().breakpoints().len(), 1);
    assert!(!dir.join("build").exists());
}

// spec BOT-9.3: game.add_bot and game.remove_bot type addbot and removebot, the skill as its
// number and the name quoted without its own quotes or control characters; a name of digits
// alone needs a skill
#[test]
fn the_bot_commands_type_addbot_and_removebot() {
    assert_eq!(
        GameAddBotParams::default().console_line().unwrap(),
        "addbot"
    );
    let named = GameAddBotParams {
        skill: Some(BotSkillParam::Nightmare),
        name: Some("Mo\"ss".to_owned()),
    };
    assert_eq!(named.console_line().unwrap(), "addbot 3 \"Moss\"");
    let easy = GameAddBotParams {
        skill: Some(BotSkillParam::Easy),
        name: None,
    };
    assert_eq!(easy.console_line().unwrap(), "addbot 0");
    let line_end = GameAddBotParams {
        skill: None,
        name: Some("Moss\nmap e1m2".to_owned()),
    };
    assert_eq!(line_end.console_line().unwrap(), "addbot \"Mossmap e1m2\"");
    let digits = GameAddBotParams {
        skill: None,
        name: Some("2".to_owned()),
    };
    assert!(
        digits.console_line().is_err(),
        "addbot would take it for the skill"
    );
    let fast = GameAddBotParams {
        skill: None,
        name: Some("2Fast".to_owned()),
    };
    assert_eq!(fast.console_line().unwrap(), "addbot \"2Fast\"");
    assert_eq!(GameRemoveBotParams::default().console_line(), "removebot");
    let gone = GameRemoveBotParams {
        name: Some("Ash".to_owned()),
    };
    assert_eq!(gone.console_line(), "removebot \"Ash\"");
}

// spec BOT-9.6: a refusal for want of a free slot is answered with how to start a game with
// room for bots; any other answer is the console's alone
#[test]
fn a_bot_refused_for_room_says_how_to_make_room() {
    let full = vec!["addbot: every client slot is taken (1 max)".to_owned()];
    let answered = GameAddBotParams::answered(full.clone());
    assert_eq!(answered.first(), full.first());
    assert_eq!(answered.last().map(String::as_str), Some(NO_ROOM_REMEDY));
    assert_eq!(answered.len(), 2);
    for wanted in [
        "coop or deathmatch",
        "preview.play",
        "preview.set_game",
        "Play options",
    ] {
        assert!(NO_ROOM_REMEDY.contains(wanted), "{wanted}");
    }
    let joined = vec!["Moss joined the game".to_owned()];
    assert_eq!(GameAddBotParams::answered(joined.clone()), joined);
    assert!(GameAddBotParams::answered(Vec::new()).is_empty());
}
