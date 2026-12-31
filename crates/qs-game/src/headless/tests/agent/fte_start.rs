// SPDX-License-Identifier: GPL-3.0-or-later

//! A game that FTE's engine starts from its own files, in the host (FS-7, FTEBI-53).

use qc_progs::Engine;

use super::{HostSpec, Install};
use crate::load::Startup;
use crate::played_level::PlayedLevel;

/// The install of a Quake game with the text files `files`, and the level that a host of FTE's
/// starts there.
fn started(files: &[(&str, &str)], startup: Startup) -> Box<PlayedLevel> {
    let spec = HostSpec {
        engine: Some(Engine::Fteqw),
        ..HostSpec::QUAKE
    };
    let install = Install::new(spec);
    for (path, text) in files {
        std::fs::write(install.0.join(path), text).unwrap();
    }
    // The program that a game's own files name.
    std::fs::copy(
        install.0.join("id1/progs.dat"),
        install.0.join("id1/other.dat"),
    )
    .unwrap();
    // Only Quake's own pictures are there, and an FTE game needs none.
    std::fs::remove_file(install.0.join("id1/gfx.wad")).unwrap();
    install.args(spec).first_map(startup).unwrap()
}

/// The program that the host says it loaded.
fn program(level: &mut PlayedLevel) -> String {
    let events = level.game.take_events();
    let loaded = events.iter().find(|event| event.0 == "progs/loaded");
    loaded.unwrap().1["path"].as_str().unwrap().to_owned()
}

fn setting(level: &PlayedLevel, name: &str) -> String {
    let host = level.game.world().host_state();
    host.setting(name).unwrap_or_default().to_owned()
}

// spec FTEBI-53.1: a new host runs the game's `quake.rc`, and one with no window does not.
// spec FTEBI-53.9: the game has no `gfx.wad`.
// spec FTEBI-53.3: a program reads which game it is from the settings.
#[test]
fn the_host_starts_a_game_from_its_files() {
    let files = [
        ("id1/quake.rc", "exec default.cfg\nset started 1\n"),
        ("id1/default.cfg", "sv_gravity 700\n"),
    ];
    let level = started(&files, Startup::Script);
    assert_eq!(setting(&level, "started"), "1");
    assert_eq!(setting(&level, "sv_gravity"), "700");
    assert_eq!(setting(&level, "com_fullgamename"), "Quake");
    let level = started(&files, Startup::Bare);
    assert_eq!(setting(&level, "started"), "");
    assert_eq!(setting(&level, "sv_gravity"), "800");
    assert_eq!(setting(&level, "com_fullgamename"), "Quake");
}

// spec FTEBI-53.6: the program that the game's own files name is the one that runs, although the
// host reads them after it has chosen a program.
#[test]
fn a_games_files_name_its_program() {
    let quakes = [("id1/quake.rc", "set started 1\n")];
    let mut level = started(&quakes, Startup::Script);
    assert_eq!(program(&mut level), "progs.dat");
    let other = [("id1/quake.rc", "set sv_progs other\nset started 1\n")];
    let mut level = started(&other, Startup::Script);
    assert_eq!(program(&mut level), "other.dat");
    assert_eq!(setting(&level, "started"), "1", "the settings are kept");
}

// spec FS-7.4: a new host tells of what it passes over in the manifest, and a kept one does not
// tell again.
#[test]
fn the_console_tells_of_a_bad_manifest() {
    let manifest = "ftemanifest 2\ngame quake\nnonsense 1\n";
    let told = |rc: &str| {
        let files = [("default.fmf", manifest), ("id1/quake.rc", rc)];
        let mut level = started(&files, Startup::Script);
        let events = level.game.take_events();
        let lines = events.iter().filter(|event| {
            event.0 == "console/line" && event.1["text"] == "Unknown token: nonsense"
        });
        lines.count()
    };
    assert_eq!(told(""), 1);
    assert_eq!(told("set sv_progs other\n"), 1, "the level is read twice");
}
