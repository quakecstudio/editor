// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use core::sync::atomic::{AtomicU32, Ordering};
use std::path::{Path, PathBuf};

use qs_vfs::{StdFs, Vfs};

use super::FteStart;

const QUAKE: &[(&str, &str)] = &[("id1/quake.rc", "exec default.cfg")];

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

/// A folder of files that is removed when the test ends.
struct Folder(PathBuf);

impl Folder {
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _gone = std::fs::remove_dir_all(&self.0);
    }
}

/// A folder with `files`.
fn folder(name: &str, files: &[(&str, &str)]) -> Folder {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("qs-sim-{name}-{}-{n}", std::process::id()));
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    Folder(root)
}

/// What `ask` makes of the start of Quake in a folder with `files` too, given the command line `line`.
fn with<T>(files: &[(&str, &str)], line: &str, ask: impl FnOnce(&FteStart<'_, StdFs>) -> T) -> T {
    let root = folder("start", &[&[("id1/pak0.pak", "")], files].concat());
    let base = root.path().to_string_lossy().into_owned();
    let words = words(line);
    let files = Vfs::fteqw(StdFs, &words, &base);
    ask(&FteStart::new(&files, &words))
}

/// The last commands of a new host in a folder with `files`, from the game's own files on.
fn files_run(files: &[(&str, &str)]) -> Vec<String> {
    let text = with(files, "", |start| start.script());
    let commands = text.lines().filter(|line| line.starts_with("exec "));
    commands.map(str::to_owned).collect()
}

// spec FTEBI-53.1: the commands run in their order, with the command line's settings twice.
#[test]
fn a_new_host_runs_its_commands_in_order() {
    let line = "-game mod +set one 1 +map start -exec my.cfg +seta two 2";
    let text = with(QUAKE, line, |start| start.script());
    let places = [
        "unbindall\n",
        "alias startmap_sp \"map start\"\n",
        "cl_warncmd 0\n",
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
        let text = with(QUAKE, line, |start| start.bare());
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
    let text = with(QUAKE, "", |start| start.bare());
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
    let root = folder("start-settings", &[("id1/pak0.pak", "")]);
    let base = root.path().to_string_lossy().into_owned();
    let words = words("-game mod");
    let files = Vfs::fteqw(StdFs, &words, &base);
    let settings = FteStart::new(&files, &words).settings();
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

    let root = folder("start-alone", &[("alone/a.txt", "")]);
    let words = self::words("-game alone");
    let files = Vfs::fteqw(StdFs, &words, &root.path().to_string_lossy());
    let settings = FteStart::new(&files, &words).settings();
    let value = |name: &str| settings.iter().find(|(had, _)| had == name).unwrap();
    assert_eq!(value("fs_gamename").1, "FTE");
    assert_eq!(value("com_gamename").1, "FTE");
    assert_eq!(value("game").1, "alone");
}

// spec FTEBI-53.6: a new game's `sv_progs` is the command line's, or else the manifest's, the last
// one given of each.
#[test]
fn a_new_games_program_is_named_before_it_runs() {
    let manifest = (
        "default.fmf",
        "game quake\n-set sv_progs one\n-set sv_progs two\nset sv_progs later\n",
    );
    let named =
        |files: &[(&str, &str)], line: &str| with(files, line, |start| start.named_program(None));
    assert_eq!(named(&[], ""), None);
    assert_eq!(named(&[manifest], "").as_deref(), Some("two"));
    let line = "+set sv_progs three +set sv_progs four";
    assert_eq!(named(&[manifest], line).as_deref(), Some("four"));
    let other_name = named(&[], "+set progs five +set other 1");
    assert_eq!(other_name.as_deref(), Some("five"));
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
