// SPDX-License-Identifier: GPL-3.0-or-later

//! The files of commands that a game for FTEQW runs, and the settings they lock (FTEBI-53).

use qc_progs::{OpcodeSet, Progs};

use super::{Running, compile_for_fteqw, ledge, running_from};
use crate::{EngineProfile, FteqwStart, LoadOptions};

/// A level of a game with `files`, whose host has run `startup`.
fn started(files: &[(&str, &str)], start: FteqwStart, startup: &str) -> Running {
    let files = files.iter();
    let files = files.map(|(name, text)| ((*name).to_owned(), text.as_bytes().to_vec()));
    let options = LoadOptions {
        profile: EngineProfile::Fteqw,
        opcodes: OpcodeSet::Fteqw,
        startup: startup.as_bytes().to_vec(),
        fteqw: start,
        ..LoadOptions::default()
    };
    let program = compile_for_fteqw("");
    running_from(&ledge(), program, "", files.collect(), options)
}

/// A level of a game with `files`.
fn game(files: &[(&str, &str)]) -> Running {
    started(files, FteqwStart::default(), "")
}

/// What the console prints when it is given `text`.
fn console(run: &mut Running, text: &str) -> String {
    let progs = Progs::read(&run.progs).unwrap();
    run.world.server.console_out.clear();
    run.world.console(text);
    run.world.execute_console(&progs);
    String::from_utf8_lossy(&run.world.server.console_out).into_owned()
}

fn setting(run: &Running, name: &str) -> String {
    let cvars = &run.world.server.builtins.engine().cvars;
    cvars.text(name).unwrap().to_owned()
}

// spec FTEBI-53.2: a file runs before the commands that wait, with `.cfg` added when it has to be.
#[test]
fn a_file_runs_before_the_rest() {
    let mut run = game(&[("go.cfg", "\u{feff}echo one\n"), ("rc", "echo two\n")]);
    let printed = console(&mut run, "exec go; echo after\n");
    assert_eq!(printed, "execing go\none\nafter\n");
    assert_eq!(console(&mut run, "exec rc\n"), "execing rc\ntwo\n");
    let missing = console(&mut run, "exec none.cfg\n");
    assert_eq!(missing, "couldn't exec none.cfg\n");
    let usage = "exec <filename> : execute a script file\n";
    assert_eq!(console(&mut run, "exec\n"), usage);
}

// spec FTEBI-53.2: a path that leaves the game is refused.
#[test]
fn a_path_out_of_the_game_is_refused() {
    let mut run = game(&[("../go.cfg", "echo out\n")]);
    for path in ["../go.cfg", "./go.cfg", "..\\go.cfg", ".\\go.cfg"] {
        let printed = console(&mut run, &format!("exec {path}\n"));
        assert_eq!(printed, format!("exec: {path} is an invalid path\n"));
    }
}

// spec FTEBI-53.2: with `cl_warncmd` off the console names no file and complains of no command.
#[test]
fn the_console_is_quiet_while_a_game_starts() {
    let mut run = game(&[("go.cfg", "echo one\nnothing_known\n")]);
    assert!(console(&mut run, "nothing_known\n").contains("nothing_known"));
    assert_eq!(console(&mut run, "cl_warncmd 0\nexec go.cfg\n"), "one\n");
    let printed = console(&mut run, "dpcompat_console 1\nexec go.cfg\n");
    assert_eq!(printed, "execing go.cfg\none\n");
    let printed = console(&mut run, "dpcompat_console 0\ndeveloper 1\nexec go.cfg\n");
    assert!(printed.starts_with("execing go.cfg\none\n"), "{printed}");
    assert!(printed.contains("Unknown command"), "{printed}");
}

// spec FTEBI-53.2: after `default.cfg` come the manifest's commands for it, and what the settings
// are then is what they go back to.
// spec FTEBI-53.4: `cvarreset` puts back the settings that fit its pattern.
#[test]
fn a_games_defaults_are_what_settings_go_back_to() {
    let start = FteqwStart {
        after_defaults: b"sv_friction 6".to_vec(),
        ..FteqwStart::default()
    };
    let files = [("default.cfg", "sv_gravity 700\nsv_friction 5\n")];
    let mut run = started(&files, start, "exec default.cfg\n");
    assert_eq!(setting(&run, "sv_gravity"), "700");
    assert_eq!(setting(&run, "sv_friction"), "6");
    let change = "sv_gravity 1; sv_friction 2; sv_stopspeed 3\n";
    console(&mut run, change);
    assert_eq!(console(&mut run, "cvarreset SV_GR*\n"), "");
    assert_eq!(setting(&run, "sv_gravity"), "700");
    assert_eq!(setting(&run, "sv_friction"), "2", "another name");
    console(&mut run, "cvarreset sv_stop?peed\n");
    assert_eq!(setting(&run, "sv_stopspeed"), "100");

    console(&mut run, "set mine 1\ncvar_lockdefaults 1\nmine 2\n");
    console(&mut run, "cvar_purgedefaults\ncvarreset *\n");
    assert_eq!(setting(&run, "sv_gravity"), "800", "the engine's");
    assert_eq!(setting(&run, "mine"), "1", "the engine has none for it");
}

// spec FTEBI-53.4: what `cvarreset` says to a wrong use.
#[test]
fn a_wrong_reset_is_told_of() {
    let mut run = game(&[]);
    console(&mut run, "sv_gravity 1\n");
    let help = console(&mut run, "cvarreset -h sv_gravity\n");
    assert!(help.starts_with("cvarreset resets all cvars"), "{help}");
    assert_eq!(console(&mut run, "cvarreset -au sv_gravity\n"), help);
    let invalid = "Invalid option for cvarreset\nUse cvarreset -h for help\n";
    assert_eq!(console(&mut run, "cvarreset -x sv_gravity\n"), invalid);
    let none = "No group or cvars given\nUse cvarreset -h for help\n";
    assert_eq!(console(&mut run, "cvarreset -a\n"), none);
    assert_eq!(setting(&run, "sv_gravity"), "1", "nothing was put back");
}

// spec FTEBI-53.2: a game with no `default.cfg` has FTE's keys, and its settings are locked.
#[test]
fn a_missing_default_cfg_is_ftes() {
    let start = FteqwStart {
        after_defaults: b"echo after them".to_vec(),
        ..FteqwStart::default()
    };
    let mut run = started(&[], start, "");
    let printed = console(&mut run, "sv_gravity 5\nexec default.cfg\n");
    assert!(printed.starts_with("execing default.cfg\n"), "{printed}");
    assert!(printed.ends_with("after them\n"), "{printed}");
    console(&mut run, "sv_gravity 6\ncvarreset sv_gravity\n");
    assert_eq!(setting(&run, "sv_gravity"), "5");
}

// spec FTEBI-53.5: nQuake's files are changed for this engine, and its bots' settings are refused.
#[test]
fn nquakes_files_are_changed() {
    let settings = "// nQuake's settings\necho ^mine\nexec configs/config.cfg\n";
    let plain = "// N Q U A K E\necho plain\n";
    let files = [
        ("mine.cfg", settings),
        ("autoexec.cfg", settings),
        ("plain.cfg", plain),
        ("other.cfg", "echo ^other\n// nQuake\n"),
        ("config.cfg", "echo own\n"),
        (
            "bots.cfg",
            "// This is nQuake's Frogbot config\necho bots\n",
        ),
    ];
    let mut run = game(&files);
    let told = |name: &str| format!("fixups for nquake config {name}: 2 replacements\n");
    for name in ["mine.cfg", "autoexec.cfg"] {
        let printed = console(&mut run, &format!("exec {name}\n"));
        assert!(printed.contains("own\n"), "{printed}");
        assert!(!printed.contains("^m"), "{printed}");
        assert!(printed.ends_with(&told(name)), "{printed}");
    }
    let printed = console(&mut run, "exec plain.cfg\n");
    assert_eq!(printed, "execing plain.cfg\nplain\n");
    let printed = console(&mut run, "exec other.cfg\n");
    assert_eq!(printed, "execing other.cfg\n^other\n", "not at its head");
    let printed = console(&mut run, "exec bots.cfg\n");
    assert!(!printed.contains("\nbots\n"), "{printed}");
    assert!(
        printed.contains("Refusing to exec nQuake's bots.cfg"),
        "{printed}"
    );

    let printed = console(&mut run, "cl_warncmd 0\nexec autoexec.cfg\n");
    let ignored = "WARNING: nquake autoexec.cfg file detected. The file has been ignored.\n";
    assert_eq!(printed, ignored);
    let printed = console(&mut run, "exec mine.cfg\n");
    assert!(printed.contains("own\n"), "only the first files: {printed}");
}
