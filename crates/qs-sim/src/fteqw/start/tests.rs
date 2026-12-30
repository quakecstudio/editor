// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qs_vfs::{StdFs, Vfs};

use super::Start;
use crate::fixtures::Folder;
use crate::world::tests::{ledge, running};

const QUAKE: &[(&str, &str)] = &[("id1/quake.rc", "exec default.cfg")];

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

/// What `ask` makes of the start of Quake in a folder with `files` too, given the command line `line`.
fn with<T>(files: &[(&str, &str)], line: &str, ask: impl FnOnce(&Start<'_>) -> T) -> T {
    let folder = Folder::new("start", &[&[("id1/pak0.pak", "")], files].concat());
    let base = folder.path().to_string_lossy().into_owned();
    let words = words(line);
    let files = Vfs::fteqw(StdFs, &words, &base);
    ask(&Start::new(&files, &words))
}

/// The last commands of a new host in a folder with `files`, from the game's own files on.
fn files_run(files: &[(&str, &str)]) -> Vec<String> {
    let text = with(files, "", |start| start.text());
    let commands = text.lines().filter(|line| line.starts_with("exec "));
    commands.map(str::to_owned).collect()
}

/// The program that `map` runs in a folder with `files`.
fn program(files: &[(&str, &str)], line: &str, map: &str) -> String {
    with(files, line, |start| start.program(map, None, None))
}

// spec FTEBI-53.1: the commands run in their order, with the command line's settings twice.
#[test]
fn a_new_host_runs_its_commands_in_order() {
    let line = "-game mod +set one 1 +map start -exec my.cfg +seta two 2";
    let text = with(QUAKE, line, |start| start.text());
    let places = [
        "unbindall\n",
        "alias startmap_sp \"map start\"\n",
        "cl_warncmd 0\n",
        "sv_gamedir \"mod\"\n",
        "set sv_bigcoords \"\"\n",
        "set \"one\" \"1\"\nexec \"my.cfg\"\nseta \"two\" \"2\"\n",
        "exec quake.rc\n",
        "cl_warncmd 1\nset \"one\" \"1\"\nexec \"my.cfg\"\nseta \"two\" \"2\"\n",
    ]
    .map(|command| text.find(command).unwrap());
    assert!(places.is_sorted(), "{text}");
    assert!(!text.contains("map\" \"start"), "only settings: {text}");
}

// spec FTEBI-53.1: a setting has two words, and an `-exec` at the very end is not read.
#[test]
fn settings_of_the_command_line_have_two_words() {
    let given = |line: &str| {
        let text = with(QUAKE, line, |start| start.bare_text());
        text.rsplit_once("cl_warncmd 1\n").unwrap().1.to_owned()
    };
    assert_eq!(given("+set one"), "");
    assert_eq!(given("+set one 1 2"), "");
    assert_eq!(given("-set one 1"), "set \"one\" \"1\"\n");
    assert_eq!(given("-exec my.cfg"), "");
    assert_eq!(given("-exec my.cfg -window"), "exec \"my.cfg\"\n");
    assert_eq!(given("+exec my.cfg -window"), "");
}

// spec FTEBI-53.1: a host with no window runs the manifest's commands and none of the files.
#[test]
fn a_host_with_no_window_runs_no_files() {
    let text = with(QUAKE, "", |start| start.bare_text());
    assert!(text.contains("set sv_bigcoords \"\"\n"), "{text}");
    assert!(!text.contains("exec"), "{text}");
}

// spec FTEBI-53.1: `quake.rc` or `hexen.rc` runs when it is as near as `default.cfg`.
#[test]
fn the_nearest_files_start_the_game() {
    let own = files_run;
    let all = ["exec default.cfg", "exec config.cfg", "exec autoexec.cfg"];
    assert_eq!(own(&[]), all[..2]);
    assert_eq!(own(&[("id1/default.cfg", "")]), all);
    let both = [("id1/default.cfg", ""), ("id1/quake.rc", "")];
    assert_eq!(own(&both), ["exec quake.rc"]);
    let nearer = [("qw/default.cfg", ""), ("id1/quake.rc", "")];
    assert_eq!(own(&nearer), all);
    let hexen2 = [("qw/hexen.rc", ""), ("id1/quake.rc", "")];
    assert_eq!(own(&hexen2), ["exec hexen.rc"]);
    let frontend = [("id1/quake.rc", ""), ("id1/frontend.cfg", "")];
    assert_eq!(own(&frontend), ["exec quake.rc", "exec frontend.cfg"]);
}

// spec FTEBI-53.3: the settings say which game it is, and where.
#[test]
fn settings_say_what_the_game_is() {
    let folder = Folder::new("start-settings", &[("id1/pak0.pak", "")]);
    let base = folder.path().to_string_lossy().into_owned();
    let words = words("-game mod");
    let files = Vfs::fteqw(StdFs, &words, &base);
    let settings = Start::new(&files, &words).settings();
    let value = |name: &str| {
        let found = settings.iter().find(|(had, _)| had == name);
        found.map(|(_, value)| value.clone()).unwrap()
    };
    assert_eq!(value("fs_gamename"), "Quake");
    assert_eq!(value("com_protocolname"), "FTE-Quake DarkPlaces-Quake");
    assert_eq!(value("fs_game"), "mod");
    assert_eq!(value("fs_gamepath"), format!("{base}/mod"));
    assert_eq!(value("fs_basepath"), format!("{base}/"));
    assert_eq!(value("fs_homepath"), format!("{base}/"));

    let folder = Folder::new("start-alone", &[("alone/a.txt", "")]);
    let words = self::words("-game alone");
    let files = Vfs::fteqw(StdFs, &words, &folder.path().to_string_lossy());
    let title = Start::new(&files, &words).settings();
    let title: Vec<_> = title.iter().take(3).map(|(_, value)| &**value).collect();
    assert_eq!(title, ["FTE", "FTE", "alone"]);
}

// spec FTEBI-53.6: the nearer of the two programs runs, and of two as near it is QuakeWorld's in a
// deathmatch without `-game`.
#[test]
fn the_nearer_program_runs() {
    let quake = ("id1/progs.dat", "");
    let both = [quake, ("id1/qwprogs.dat", "")];
    assert_eq!(program(&[quake], "", "start"), "progs.dat");
    assert_eq!(program(&[both[1]], "", "start"), "qwprogs.dat");
    assert_eq!(program(&both, "", "start"), "progs.dat");
    assert_eq!(program(&both, "+set deathmatch 1", "start"), "qwprogs.dat");
    let game = "-game mod +set deathmatch 1";
    assert_eq!(program(&both, game, "start"), "progs.dat");
    let nearer = [quake, ("mod/qwprogs.dat", "")];
    assert_eq!(program(&nearer, "-game mod", "start"), "qwprogs.dat");
    // The new game's own `deathmatch` counts before the command line's.
    let asked = with(&both, "+set deathmatch 1", |start| {
        start.program("start", None, Some("0"))
    });
    assert_eq!(asked, "progs.dat");
}

// spec FTEBI-53.6: `maplist.txt` gives a map its program, when it is as near as the usual one.
#[test]
fn a_list_gives_maps_their_programs() {
    let list = "2\nDemo1 one.dat more\nstart \"two.dat\"\nlast three.dat\n";
    let programs = [
        ("id1/maplist.txt", list),
        ("id1/progs.dat", ""),
        ("id1/one.dat", ""),
        ("id1/two.dat", ""),
        ("id1/three.dat", ""),
    ];
    assert_eq!(program(&programs, "", "demo1"), "one.dat");
    assert_eq!(program(&programs, "", "START"), "two.dat");
    assert_eq!(
        program(&programs, "", "last"),
        "progs.dat",
        "past the count"
    );
    let nearer = [&programs[..], &[("mod/progs.dat", "")]].concat();
    assert_eq!(program(&nearer, "-game mod", "start"), "progs.dat");
}

// spec FTEBI-53.6: the setting `pr_ssqc_progs` comes first, and a file that is missing gives way.
#[test]
fn a_setting_names_the_program() {
    let files = [("id1/progs.dat", ""), ("id1/mine.dat", "")];
    let named = |name: &str| program(&files, &format!("+set pr_ssqc_progs {name}"), "start");
    assert_eq!(named("mine"), "mine.dat");
    assert_eq!(named("mine.dat"), "mine.dat");
    assert_eq!(named("missing"), "progs.dat");
    assert_eq!(named("*mine"), "progs.dat");
    assert_eq!(named(&"m".repeat(64)), "progs.dat");
    let only = [("id1/qwprogs.dat", "")];
    let missing = program(&only, "+set pr_ssqc_progs missing", "start");
    assert_eq!(missing, "qwprogs.dat");
    assert_eq!(program(&[], "", "start"), "progs.dat", "none is there");
}

// spec FTEBI-53.6: a later level goes by the settings that the last one left.
#[test]
fn a_later_level_goes_by_the_hosts_settings() {
    let files = [("id1/progs.dat", ""), ("id1/mine.dat", "")];
    let line = "+set pr_ssqc_progs mine";
    let run = running(&ledge(), "", "", Vec::new());
    let host = run.world.host_state();
    let later = with(&files, line, |start| {
        start.program("start", Some(&host), None)
    });
    assert_eq!(later, "progs.dat");
}

// spec FTEBI-53.7: the first map is the alias's, or the first of FTE's that is there.
#[test]
fn a_game_opens_on_its_first_map() {
    let first = |files: &[(&str, &str)]| with(files, "", |start| start.first_map());
    assert_eq!(first(&[]), None);
    let both = [("id1/maps/start.bsp", ""), ("id1/maps/demo1.bsp", "")];
    assert_eq!(first(&both).as_deref(), Some("start"));
    let hexen2 = [("id1/maps/demo1.bsp", ""), ("id1/maps/c0a0.bsp", "")];
    assert_eq!(first(&hexen2).as_deref(), Some("demo1"));
    let nehahra = [("id1/maps/start.bsp", ""), ("id1/maps/nehstart.bsp", "")];
    let opened = with(&nehahra, "-nehahra", |start| start.first_map());
    assert_eq!(opened.as_deref(), Some("nehstart"));
}
