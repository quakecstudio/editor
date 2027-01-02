// SPDX-License-Identifier: GPL-3.0-or-later

//! The files of a program whose frame a debugger runs again, and of one whose level stays.

use std::path::{Path, PathBuf};

use qc_builtins::system::Host;
use qc_progs::{Engine, Game as GameKind, GameProfile};
use qs_sim::GameFolder;
use qs_vfs::{FS_POP_PATH, FS_POP_TABLE, StdFs, Vfs};

use super::*;

/// Map entities that write files: one more `x` in a think or in a spawn function, and a file that stays
/// open.
const WRITERS: &str = "\
float(string name, float mode) fopen = #110;
void(float file) fclose = #111;
string(float file) fgets = #112;
void(float file, string text) fputs = #113;
float kept;
void() add = {
    local float from, to;
    from = fopen(\"log.txt\", 0);
    to = fopen(\"log.txt\", 2);
    if (from > 0) fputs(to, fgets(from));
    fputs(to, \"x\");
    fclose(from);
    fclose(to);
};
void() log_think = {
    add();
    self.count = 7;
};
void() info_log = { self.think = log_think; self.nextthink = 0.05; };
void() info_spawned = {
    add();
    self.count = 8;
};
void() keep_think = { fputs(kept, \"more \"); self.nextthink = time + 0.1; };
void() info_keep = {
    kept = fopen(\"kept.txt\", 2);
    fputs(kept, \"start \");
    self.think = keep_think;
    self.nextthink = 0.05;
};
";

/// A folder on the disk with the game of a test, which it takes away at its end.
struct Disk(PathBuf);

impl Disk {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("qs-game-files-{name}-{}", std::process::id()));
        let _gone = std::fs::remove_dir_all(&root);
        // FS-4.2: the full game, which reads files in folders.
        let pop = FS_POP_TABLE.iter().flat_map(|word| word.to_be_bytes());
        std::fs::create_dir_all(root.join("id1/gfx")).unwrap();
        std::fs::write(root.join("id1").join(FS_POP_PATH), pop.collect::<Vec<u8>>()).unwrap();
        Self(root)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// What the program's file `name` has on the disk.
    fn text(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.0.join("id1/data").join(name)).ok()
    }

    /// A world of [`SOURCE`] and [`WRITERS`] on vkQuake with a `classname` in its map, not spawned.
    fn prepared(&self, progs: &Progs<'_>, classname: &str) -> World {
        let lump = format!(
            "{{\n\"classname\" \"worldspawn\"\n}}\n{{\n\"classname\" \"{classname}\"\n}}\n"
        );
        let map = floor(Box::leak(lump.into_bytes().into_boxed_slice()));
        let files = Vfs::new(StdFs, &[""; 0], self.0.to_str().unwrap()).unwrap();
        let options = LoadOptions {
            profile: GameProfile::new(GameKind::Quake, Engine::VkQuake).unwrap(),
            system: Some(Host::Given(Rc::new(GameFolder::new(Rc::new(files))))),
            ..LoadOptions::default()
        };
        World::prepare(progs, "test", &map, Rc::new(|_| None), options).unwrap()
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        let _gone = std::fs::remove_dir_all(&self.0);
    }
}

fn source() -> String {
    format!("{SOURCE}{WRITERS}")
}

/// The line of [`source`] with `text`.
fn line(text: &str) -> i32 {
    let source = source();
    let before = source.get(..source.find(text).unwrap()).unwrap();
    i32::try_from(before.matches('\n').count() + 1).unwrap()
}

/// A game with `classname` in its map, and a breakpoint at the line with `text`.
fn playing(disk: &Disk, classname: &str, text: &str) -> Game {
    let (bytes, lno) = progs_of(&source());
    let progs = Progs::read(&bytes).unwrap();
    let mut world = disk.prepared(&progs, classname);
    world.spawn_map(&progs).unwrap();
    world.connect(&progs).unwrap();
    let statement = resolve(&progs, &lno.lines, "t.qc", line(text)).unwrap();
    let mut game = Game::new(world, bytes.clone(), Reporting::Bridge);
    game.set_lines(lno.lines);
    game.debugger()
        .set_breakpoint(statement, BreakpointEdit::Set);
    game
}

// spec WORLD-9.8: a frame that the debugger runs again writes its files once.
#[test]
fn a_replayed_frame_writes_its_files_once() {
    let disk = Disk::new("replayed");
    let mut game = playing(&disk, "info_log", "    self.count = 7;");
    for _ in 0..5 {
        game.frame(0.1);
    }
    assert_eq!(game.state, State::Paused);
    assert_eq!(disk.text("log.txt").as_deref(), Some("x"));
    let mut session = Session::new();
    let init = json!({ "protocolVersion": "3.0", "client": { "name": "test" } });
    session.handle(&mut game, request(0, "initialize", &init));
    let step = json!({ "kind": "statement" });
    call(&mut game, &mut session, "step", &step).unwrap();
    assert_eq!(disk.text("log.txt").as_deref(), Some("x"), "stepped");
    call(&mut game, &mut session, "resume", &json!({})).unwrap();
    assert_eq!(game.state, State::Running);
    assert_eq!(disk.text("log.txt").as_deref(), Some("x"), "gone on");
    // The frame has ended, so what it wrote stays.
    game.world().system().undo_changes();
    assert_eq!(disk.text("log.txt").as_deref(), Some("x"), "kept");
}

// spec WORLD-9.8: a held load's spawning leaves no file, since the level loads again.
#[test]
fn a_held_load_leaves_no_file() {
    let disk = Disk::new("held");
    let (bytes, lno) = progs_of(&source());
    let progs = Progs::read(&bytes).unwrap();
    let mut world = disk.prepared(&progs, "info_spawned");
    let text = "    self.count = 8;";
    let statement = resolve(&progs, &lno.lines, "t.qc", line(text)).unwrap();
    let mut debugger = Debugger::new(lno.lines.clone());
    debugger.set_breakpoint(statement, BreakpointEdit::Set);
    let held = HeldSpawn::spawn(&mut world, &progs, debugger)
        .unwrap()
        .unwrap();
    assert_eq!(disk.text("log.txt").as_deref(), Some("x"), "stopped");
    let level = next_level("test", &world);
    let mut game = Game::new(world, bytes.clone(), Reporting::Bridge);
    game.set_lines(lno.lines);
    game.hold_load(held, level, "progs.dat");
    game.debugger().finish();
    assert_eq!(game.replay(&progs), FrameEnd::Ran);
    assert_eq!(disk.text("log.txt"), None);
}

fn next_level(map: &str, world: &World) -> NextLevel {
    NextLevel {
        map: map.to_owned(),
        carried: None,
        host: world.host_state(),
        connection: Connection::New,
        spot: None,
        arrival: None,
    }
}

// spec CLIENT-12.2, FTEBI-11.7: the program of a level that stays has the files that it had open, whether the
// host tried another level or a saved game.
#[test]
fn a_level_that_stays_keeps_its_open_files() {
    for name in ["level", "saved"] {
        let disk = Disk::new(name);
        let words = ["quakec-engine", "-basedir", disk.path().to_str().unwrap()];
        let words = engine_style(words.map(str::to_owned));
        let args = <Args as clap::Parser>::try_parse_from(words).unwrap();
        // A map that is there, but is none.
        std::fs::create_dir_all(disk.path().join("id1/maps")).unwrap();
        for map in ["broken", "test"] {
            std::fs::write(disk.path().join(format!("id1/maps/{map}.bsp")), b"").unwrap();
        }
        let mut game = playing(&disk, "info_keep", "    self.count = 7;");
        let mut demos = Demos::new();
        let mut client = qs_client::Client::new(qs_client::MissionPacks::Standard);
        let level = next_level("broken", game.world());
        let actions = match name {
            "level" => vec![HostAction::Level(level)],
            _ => ["s0"; 2]
                .map(str::to_owned)
                .into_iter()
                .zip([HostAction::Save, HostAction::Load])
                .map(|(name, action)| action(name))
                .collect(),
        };
        for action in actions {
            let outcome = args.act(&mut game, action, (&mut demos, &mut client));
            assert!(matches!(outcome, Outcome::Stay), "{name}");
        }
        assert_eq!(disk.text("kept.txt").as_deref(), Some("start "), "{name}");
        game.frame(0.1);
        drop(game);
        let text = disk.text("kept.txt").unwrap();
        assert!(text.starts_with("start more "), "{name}: {text}");
    }
}
