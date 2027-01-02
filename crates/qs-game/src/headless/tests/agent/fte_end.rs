// SPDX-License-Identifier: GPL-3.0-or-later

//! What a program of FTE's hears when its level ends, in the host (FTEBI-38).

use qc_progs::Engine;
use serde_json::json;

use super::{Host, HostSpec};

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
    let mut host = Host::of(HostSpec {
        engine: Some(Engine::Fteqw),
        pragma: "#pragma target fte\n",
        setup: TELLS_ENDS,
        ..HostSpec::QUAKE
    });
    let file = host._install.0.join("fte/data/ends.txt");
    let ends = || std::fs::read_to_string(&file).unwrap_or_default();
    let run = |host: &mut Host, command: &str| {
        host.call("console", &json!({ "command": command }));
        for _ in 0..10 {
            host.frame();
        }
    };
    assert_eq!(ends(), "");
    run(&mut host, "map floor2");
    assert_eq!(ends(), "floor ");
    let state = host.world.level.game.world().host_state();
    assert_eq!(state.setting("hostname"), Some("floor"));
    run(&mut host, "disconnect");
    assert_eq!(ends(), "floor floor2 ");
    run(&mut host, "map floor");
    assert_eq!(
        ends(),
        "floor floor2 ",
        "a server that has stopped ends no level"
    );
    let Host {
        _install, world, ..
    } = host;
    drop(world);
    assert_eq!(ends(), "floor floor2 floor ");
}
