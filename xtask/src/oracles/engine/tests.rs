// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "test code: a failed unwrap, index or panic is a failed test"
)]

use qc_trace::{Changes, GlobalChange, Record, Text};

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{
    Game, Launch, QUAKE_WORLD_PROGS, check, describe, first_line_difference, record, run_once,
    summary,
};
use crate::exec::{Fake, Reply};
use crate::oracles::Oracles;
use crate::oracles::testing::{args, fake_oracles, fresh_dir};

fn frame(frame: u32) -> Record {
    Record::Frame {
        frame,
        changes: Changes::default(),
    }
}

// spec TRACE-4.11, TRACE-4.12: an engine trace's records are frame 0, then frames numbered
// from 1 in order, and strings, with one error record last; anything else is not one
#[test]
fn an_engine_trace_is_frames_and_strings() {
    let string = Record::String {
        value: 7,
        text: Text::new(b"e1m1".to_vec()).expect("no NUL"),
    };
    assert_eq!(summary(&[frame(0), frame(1), string, frame(2)]), Ok(2));
    assert_eq!(summary(&[]), Ok(0));
    assert_eq!(summary(&[frame(0)]), Ok(0));
    assert!(summary(&[frame(1)]).is_err(), "frame 0 missing");
    assert!(summary(&[frame(0), frame(2)]).is_err(), "frame 1 missing");
    assert!(
        summary(&[frame(0), frame(1), frame(1)]).is_err(),
        "a repeat"
    );
    let exit = Record::Exit {
        changes: Changes::default(),
    };
    assert!(summary(&[frame(0), exit]).is_err());
    let error = Record::Error {
        function: 3,
        statement: 40,
        message: Text::new(b"NULL function".to_vec()).expect("no NUL"),
        changes: Changes::default(),
    };
    assert_eq!(
        summary(&[frame(0), frame(1), error.clone()]),
        Ok(1),
        "a run error ends the trace"
    );
    assert!(
        summary(&[error, frame(1)]).is_err(),
        "an error is the last record"
    );
}

fn header() -> qc_trace::Header {
    qc_trace::Header::new(1, 888, 108, 195, 10).expect("a valid header")
}

fn string(value: u32, text: &[u8]) -> Record {
    Record::String {
        value,
        text: Text::new(text.to_vec()).expect("no NUL"),
    }
}

fn global(slot: u32, bits: u32) -> Changes {
    Changes::new(vec![qc_trace::GlobalChange { slot, bits }], Vec::new()).expect("one change")
}

// spec TRACE-7.3: two builds that give their engine strings other values give the same
// canonical form, the values numbered by first appearance wherever they are; other values,
// and a trace whose strings name other texts, still differ
#[test]
fn the_canonical_form_numbers_engine_strings() {
    let trace = |a: u32, b: u32, text: &[u8]| qc_trace::Trace {
        header: header(),
        records: vec![
            string(a, b"e1m1"),
            string(b, text),
            Record::Frame {
                frame: 1,
                changes: global(3, b),
            },
        ],
    };
    let one = super::canonical(&trace(0x0400_0000, 0x0500_0000, b"start")).unwrap();
    let two = super::canonical(&trace(0x0700_0010, 0x0100_0000, b"start")).unwrap();
    assert_eq!(one, two);
    let Record::Frame { changes, .. } = &one.records[2] else {
        panic!("a frame");
    };
    assert_eq!(changes.globals()[0].bits, 0xffff_0001);
    let other = super::canonical(&trace(0x0400_0000, 0x0500_0000, b"end")).unwrap();
    assert_ne!(one, other);
    assert_eq!(super::first_difference(&one, &other), 1);
    assert_eq!(super::first_difference(&one, &one), 3);
}

#[test]
fn a_difference_names_the_slots_that_differ() {
    let with = |bits: &[(u32, u32)]| Record::Frame {
        frame: 1,
        changes: Changes::new(
            bits.iter()
                .map(|&(slot, bits)| GlobalChange { slot, bits })
                .collect(),
            Vec::new(),
        )
        .unwrap(),
    };
    let ours = with(&[(28, 0x384), (31, 1)]);
    let recorded = with(&[(28, 0x8214), (31, 1), (40, 2)]);
    assert_eq!(
        describe(Some(&ours), Some(&recorded)),
        "global 28: 00000384 recorded 00008214, global 40: - recorded 00000002"
    );
    assert!(describe(Some(&ours), None).ends_with("recorded no record"));
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

/// A base folder with an `id1`, and an asset cache whose QuakeWorld QuakeC holds `qwprogs.dat`
/// when `progs` is set, under a fresh directory named `name`.
fn quake_world_assets(name: &str, progs: bool) -> (PathBuf, PathBuf, PathBuf) {
    let dir = fresh_dir(name);
    let base = dir.join("base");
    fs::create_dir_all(base.join("id1")).unwrap();
    let assets = dir.join("assets");
    let qw = assets.join("codebase").join("quakeworld");
    fs::create_dir_all(&qw).unwrap();
    if progs {
        fs::write(qw.join(QUAKE_WORLD_PROGS), b"progs").unwrap();
    }
    (dir, base, assets)
}

// WinQuake's server runs where xtask does, with the engine words it was given, and writes no
// signon schedule
#[test]
fn quake_runs_with_its_words_where_xtask_runs() {
    let fake = Fake::new(|_: &Command| Reply::exit(0));
    let oracles = fake_oracles(&fresh_dir("quake-launch"), &fake);
    let engine = words(&["-basedir", "/a/long/path/to/the/game"]);
    let launch = Game::Quake.launch(&oracles, &engine, None).unwrap();
    assert_eq!(
        launch,
        Launch {
            dir: None,
            words: engine
        }
    );
    assert_eq!(Game::Quake.signon(Path::new("t/run.trace")), None);
    assert_eq!(
        Game::QuakeWorld.signon(Path::new("t/run.trace")),
        Some(PathBuf::from("t/run.signon"))
    );
    assert_eq!(Game::Quake.program(&oracles), Path::new("engine-oracle"));
    assert_eq!(Game::QuakeWorld.program(&oracles), Path::new("qwsv-oracle"));
}

// QuakeWorld's server runs in a folder of the oracles' own whose id1 links to the -basedir's and
// whose qw links to the cached QuakeWorld QuakeC, with -basedir . and the other words kept
#[test]
fn quake_world_runs_in_a_folder_of_links() {
    let (dir, base, assets) = quake_world_assets("qw-launch", true);
    let fake = Fake::new(|_: &Command| Reply::exit(0));
    let oracles = fake_oracles(&dir.join("work"), &fake);
    let engine = words(&[
        "+set",
        "deathmatch",
        "1",
        "-basedir",
        base.to_str().unwrap(),
    ]);
    let launch = Game::QuakeWorld
        .launch(&oracles, &engine, Some(&assets))
        .unwrap();
    let root = launch.dir.clone().unwrap();
    assert_eq!(root.parent(), Some(dir.join("work").as_path()));
    assert!(
        root.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("qwsv-root-")
    );
    assert_eq!(
        launch.words,
        words(&["+set", "deathmatch", "1", "-basedir", "."])
    );
    assert_eq!(
        fs::canonicalize(root.join("id1")).unwrap(),
        fs::canonicalize(base.join("id1")).unwrap()
    );
    assert!(root.join("qw").join(QUAKE_WORLD_PROGS).is_file());
    // A second run finds the links in place.
    let again = Game::QuakeWorld
        .launch(&oracles, &engine, Some(&assets))
        .unwrap();
    assert_eq!(again, launch);
    // Another base folder runs in a folder of its own.
    let other = dir.join("other");
    fs::create_dir_all(other.join("id1")).unwrap();
    let elsewhere = Game::QuakeWorld
        .launch(
            &oracles,
            &words(&["-basedir", other.to_str().unwrap()]),
            Some(&assets),
        )
        .unwrap();
    assert_ne!(elsewhere.dir, launch.dir);
    assert_eq!(
        fs::canonicalize(root.join("id1")).unwrap(),
        fs::canonicalize(base.join("id1")).unwrap(),
        "the first folder's id1 is left alone"
    );
}

// QuakeWorld's server needs a -basedir with a value, an asset cache, the cached qwprogs.dat and
// an id1 under the -basedir; each missing one is an error before the oracle runs
#[test]
fn quake_world_refuses_what_it_cannot_run_on() {
    let (dir, base, assets) = quake_world_assets("qw-refuse", false);
    let fake = Fake::new(|_: &Command| Reply::exit(0));
    let oracles = fake_oracles(&dir.join("work"), &fake);
    let launch = |engine: &[&str], assets: Option<&Path>| {
        Game::QuakeWorld.launch(&oracles, &words(engine), assets)
    };
    let base = base.to_str().unwrap();
    assert!(launch(&[], Some(&assets)).unwrap_err().contains("-basedir"));
    assert!(
        launch(&["-basedir"], Some(&assets))
            .unwrap_err()
            .contains("-basedir")
    );
    assert!(
        launch(&["-basedir", base], None)
            .unwrap_err()
            .contains("QS_TEST_ASSETS")
    );
    let missing = launch(&["-basedir", base], Some(&assets)).unwrap_err();
    assert!(missing.contains("corpus fetch quakeworld"), "{missing}");
    fs::write(
        assets.join("codebase/quakeworld").join(QUAKE_WORLD_PROGS),
        b"progs",
    )
    .unwrap();
    let no_id1 = dir.join("empty");
    fs::create_dir_all(&no_id1).unwrap();
    assert!(launch(&["-basedir", no_id1.to_str().unwrap()], Some(&assets)).is_err());
    assert!(launch(&["-basedir", base], Some(&assets)).is_ok());
}

// The oracle is given absolute paths, since QuakeWorld's runs in a folder of its own, and the
// signon schedule's path beside the trace
#[test]
fn a_run_names_its_files_by_absolute_paths() {
    let given = std::sync::Mutex::new(Vec::new());
    let fake = Fake::new(|command: &Command| {
        given.lock().unwrap().push(args(command));
        Reply::exit(0)
    });
    let oracles = fake_oracles(&fresh_dir("absolute"), &fake);
    run_once(
        &oracles,
        Game::Quake,
        Path::new("r/start.route"),
        Path::new("t/start.trace"),
        &words(&["-basedir", "g"]),
        None,
    )
    .unwrap();
    let here = std::env::current_dir().unwrap();
    let given = given.lock().unwrap().clone();
    let [args] = given.as_slice() else {
        panic!("one run: {given:?}")
    };
    // Compared by components, since the separators the OS writes differ.
    let (script, trace) = (&args[0], &args[1]);
    assert!(script.is_absolute() && trace.is_absolute(), "{args:?}");
    assert!(
        script.starts_with(&here) && script.ends_with("r/start.route"),
        "{args:?}"
    );
    assert!(
        trace.starts_with(&here) && trace.ends_with("t/start.trace"),
        "{args:?}"
    );
    assert_eq!(args[2..], [PathBuf::from("-basedir"), PathBuf::from("g")]);
    let failing = Fake::new(|_: &Command| Reply {
        stderr: "no map".to_owned(),
        ..Reply::exit(4)
    });
    let oracles = fake_oracles(&fresh_dir("absolute-failing"), &failing);
    let error = run_once(
        &oracles,
        Game::Quake,
        Path::new("a"),
        Path::new("b"),
        &[],
        None,
    )
    .unwrap_err();
    assert!(error.contains("no map"), "{error}");
}

fn encoded(frames: u32) -> Vec<u8> {
    qc_trace::encode(&qc_trace::Trace {
        header: header(),
        records: (0..=frames).map(frame).collect(),
    })
}

// QuakeWorld's check fails when the two runs' signon schedules differ or the schedule differs
// from the recorded one, and passes, recording the schedule beside the trace, when they agree
#[test]
fn quake_worlds_check_compares_signon_schedules() {
    let (dir, base, assets) = quake_world_assets("signon-check", true);
    let trace = dir.join("run.trace");
    let script = dir.join("start.route");
    let engine = words(&["-basedir", base.to_str().unwrap()]);
    // The oracle writes a two-frame trace, and a schedule that names `new` on the second run
    // when `differ` is set.
    let oracle = |differ: bool| {
        move |command: &Command| {
            let args = args(command);
            let (out, signon) = (args[1].clone(), args[2].clone());
            let second = out.to_string_lossy().ends_with(".again.trace");
            let text = if differ && second {
                "3 1 new\n"
            } else {
                "2 1 connect\n"
            };
            Reply {
                files: vec![(out, encoded(2)), (signon, text.as_bytes().to_vec())],
                ..Reply::exit(0)
            }
        }
    };
    let check = |oracles: &Oracles<'_>, expect: Option<&Path>| {
        check(
            oracles,
            Game::QuakeWorld,
            &script,
            &trace,
            expect,
            &engine,
            Some(&assets),
        )
    };
    let differing = Fake::new(oracle(true));
    let oracles = fake_oracles(&dir.join("work"), &differing);
    assert_eq!(
        check(&oracles, None),
        Ok(false),
        "the runs' schedules differ"
    );
    let agreeing = Fake::new(oracle(false));
    let oracles = fake_oracles(&dir.join("work"), &agreeing);
    assert_eq!(check(&oracles, None), Ok(true));
    let recorded = dir.join("start.expected.jsonl");
    record(Game::QuakeWorld, &trace, &recorded).unwrap();
    assert_eq!(
        fs::read_to_string(recorded.with_extension("signon")).unwrap(),
        "2 1 connect\n"
    );
    assert_eq!(check(&oracles, Some(&recorded)), Ok(true));
    fs::write(recorded.with_extension("signon"), "9 1 connect\n").unwrap();
    assert_eq!(
        check(&oracles, Some(&recorded)),
        Ok(false),
        "the schedule differs from the recorded one"
    );
}

// A signon schedule that differs names the first line where it does, and a schedule cut short
// names its end
#[test]
fn a_schedule_difference_names_its_first_line() {
    assert_eq!(
        first_line_difference(b"2 1 connect\n3 1 new\n", b"2 1 connect\n4 1 new\n"),
        "line 2: `3 1 new` against `4 1 new`"
    );
    assert_eq!(
        first_line_difference(b"2 1 connect\n3 1 new", b"2 1 connect"),
        "line 2: `3 1 new` against `(end)`"
    );
    assert_eq!(first_line_difference(b"a\n", b"a\n"), "the same lines");
}

// Hexen II's server runs in a folder of the oracles' own whose data1 holds copies of the
// -basedir's files, never its level states, and the words lose -basedir; a run clears the level
// states the last one wrote; with no -basedir and value it is an error before the oracle runs
#[test]
fn hexen2_runs_in_a_folder_of_copies() {
    let dir = fresh_dir("h2-launch");
    let base = dir.join("base");
    fs::create_dir_all(base.join("data1")).unwrap();
    fs::write(base.join("data1").join("pak0.pak"), b"pak").unwrap();
    fs::write(base.join("data1").join("demo1.gip"), b"install's state").unwrap();
    let fake = Fake::new(|_: &Command| Reply::exit(0));
    let oracles = fake_oracles(&dir.join("work"), &fake);
    let engine = words(&["+_cl_playerclass", "2", "-basedir", base.to_str().unwrap()]);
    let launch = Game::Hexen2.launch(&oracles, &engine, None).unwrap();
    let root = launch.dir.clone().unwrap();
    assert!(
        root.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("hexen2-root-")
    );
    assert_eq!(launch.words, words(&["+_cl_playerclass", "2"]));
    let data1 = root.join("data1");
    assert_eq!(fs::read(data1.join("pak0.pak")).unwrap(), b"pak");
    assert!(!data1.join("demo1.gip").exists());
    fs::write(data1.join("demo2.gip"), b"a run's state").unwrap();
    let again = Game::Hexen2.launch(&oracles, &engine, None).unwrap();
    assert_eq!(again, launch);
    assert!(!data1.join("demo2.gip").exists());
    assert_eq!(
        fs::read(base.join("data1").join("demo1.gip")).unwrap(),
        b"install's state",
        "the install is only read"
    );
    for engine in [&[][..], &["-basedir"][..]] {
        let refused = Game::Hexen2.launch(&oracles, &words(engine), None);
        assert!(refused.unwrap_err().contains("-basedir"));
    }
    assert_eq!(Game::Hexen2.program(&oracles), Path::new("hexen2-oracle"));
    assert_eq!(Game::Hexen2.signon(Path::new("t/run.trace")), None);
}

// spec VIEWDIFF-7.1: uHexen2 reads copies of the install's data1 and portals, subfolders and
// all, never its level states, and a copy's level states are cleared before each run
#[test]
fn hexen2_runs_on_a_copy_of_its_game_folders() {
    let dir = fresh_dir("hexen2-launch");
    let base = dir.join("install");
    let data1 = base.join("data1");
    fs::create_dir_all(data1.join("maps")).unwrap();
    fs::create_dir_all(base.join("portals")).unwrap();
    fs::write(data1.join("pak0.pak"), b"pak").unwrap();
    fs::write(data1.join("maps").join("demo1.ent"), b"{}").unwrap();
    fs::write(data1.join("demo1.gip"), b"state").unwrap();
    fs::write(base.join("portals").join("pak3.pak"), b"pack").unwrap();
    let fake = Fake::new(|_: &Command| Reply::exit(0));
    let oracles = fake_oracles(&dir.join("work"), &fake);
    let engine = words(&["-basedir", base.to_str().unwrap(), "-portals"]);
    let launch = Game::Hexen2.launch(&oracles, &engine, None).unwrap();
    assert_eq!(launch.words, words(&["-portals"]));
    let root = launch.dir.unwrap();
    assert_eq!(
        fs::read(root.join("data1").join("pak0.pak")).unwrap(),
        b"pak"
    );
    assert_eq!(
        fs::read(root.join("data1").join("maps").join("demo1.ent")).unwrap(),
        b"{}"
    );
    assert_eq!(
        fs::read(root.join("portals").join("pak3.pak")).unwrap(),
        b"pack"
    );
    assert!(!root.join("data1").join("demo1.gip").exists());
    // A level state a run left is gone before the next.
    fs::write(root.join("data1").join("keep1.gip"), b"left").unwrap();
    Game::Hexen2.launch(&oracles, &engine, None).unwrap();
    assert!(!root.join("data1").join("keep1.gip").exists());
    // An install without the mission pack has no portals copy.
    let plain = dir.join("plain");
    fs::create_dir_all(plain.join("data1")).unwrap();
    let launch = Game::Hexen2
        .launch(
            &oracles,
            &words(&["-basedir", plain.to_str().unwrap()]),
            None,
        )
        .unwrap();
    assert!(!launch.dir.unwrap().join("portals").exists());
}
