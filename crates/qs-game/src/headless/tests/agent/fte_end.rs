// SPDX-License-Identifier: GPL-3.0-or-later

//! What a program of FTE's hears when its level ends, in the host (FTEBI-38).

use qc_progs::Engine;
use qs_sim::debug::{BreakpointEdit, Debugger};
use serde_json::json;

use super::{Host, HostSpec};

/// The game with a program that [`TELLS_ENDS`].
fn host() -> Host {
    Host::of(HostSpec {
        engine: Some(Engine::Fteqw),
        pragma: "#pragma target fte\n",
        setup: TELLS_ENDS,
        ..HostSpec::QUAKE
    })
}

/// What the program wrote as its levels ended.
fn ends(host: &Host) -> String {
    let file = host._install.0.join("fte/data/ends.txt");
    std::fs::read_to_string(file).unwrap_or_default()
}

/// Gives the console `command` and runs some frames.
fn run(host: &mut Host, command: &str) {
    host.call("console", &json!({ "command": command }));
    for _ in 0..10 {
        host.frame();
    }
}

/// Writes the name of each level that ends to a file, and keeps it in a setting.
const TELLS_ENDS: &str = "\
float(string name, float mode) fopen = #110;
void(float file) fclose = #111;
void(float file, string text) fputs = #113;
void(string name, string value) cvar_set = #72;
void() SV_Shutdown = {
    local float file = fopen(\"ends.txt\", 1);
    fputs(file, mapname);
    fputs(file, \" \");
    fclose(file);
    cvar_set(\"hostname\", mapname);
};
void() setup = {};
";

// spec FTEBI-38.9: the program hears once that its level ends: when another level starts, when the
// server stops, and when the host does. What it sets then, the next level has.
#[test]
fn a_program_hears_that_its_level_ends() {
    let mut host = host();
    let file = host._install.0.join("fte/data/ends.txt");
    assert_eq!(ends(&host), "");
    run(&mut host, "map floor2");
    assert_eq!(ends(&host), "floor ");
    let state = host.world.level.game.world().host_state();
    assert_eq!(state.setting("hostname"), Some("floor"));
    run(&mut host, "disconnect");
    assert_eq!(ends(&host), "floor floor2 ");
    run(&mut host, "map floor");
    assert_eq!(
        ends(&host),
        "floor floor2 ",
        "a server that has stopped ends no level"
    );
    let Host {
        _install, world, ..
    } = host;
    drop(world);
    let last = std::fs::read_to_string(&file).unwrap();
    assert_eq!(last, "floor floor2 floor ");
}

// spec FTEBI-38.9: a level that goes on has not ended, whatever was asked for
// spec FS-7.6: a game is saved in a folder that was not there
#[test]
fn a_program_hears_nothing_of_a_level_that_is_not_there() {
    let mut host = host();
    run(&mut host, "map nowhere");
    assert_eq!(ends(&host), "");
    run(&mut host, "save one");
    let save = host._install.0.join("fte/one.sav");
    let text = std::fs::read_to_string(&save).unwrap();
    std::fs::write(&save, text.replace("\nfloor\n", "\nnowhere\n")).unwrap();
    run(&mut host, "load one");
    assert_eq!(ends(&host), "");
}

// spec FTEBI-38.9, WORLD-9.7: a load that a breakpoint held ends no level of its own, and the level
// that follows has what the last one's program set
#[test]
fn a_held_load_ends_no_level() {
    let mut host = host();
    let game = &mut host.world.level.game;
    let spawns = game
        .with_progs(|_, progs| {
            progs
                .ed_find_function(b"worldspawn")
                .unwrap()
                .first_statement
        })
        .unwrap();
    let mut debugger = Debugger::new(Vec::new());
    debugger.set_breakpoint(spawns, BreakpointEdit::Set);
    game.world_mut().set_debugger(Some(debugger));
    run(&mut host, "map floor2");
    assert!(host.world.level.game.holds_load());
    assert_eq!(ends(&host), "floor ");
    host.call("resume", &json!({}));
    for _ in 0..10 {
        host.frame();
    }
    assert!(!host.world.level.game.holds_load());
    assert_eq!(host.world.level.map, "floor2");
    assert_eq!(ends(&host), "floor ");
    let state = host.world.level.game.world().host_state();
    assert_eq!(state.setting("hostname"), Some("floor"));
}
