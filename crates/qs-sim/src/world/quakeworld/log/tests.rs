// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::rc::Rc;

use qc_progs::{Game, Progs, ReadOptions};
use qc_types::Slot;

use super::super::tests::{
    TIC, checked_models, first, quake_world_progs_with, second, settled_with, sign_on,
};
use super::super::{FileRefused, Files, MemoryFiles, ServerFiles};
use super::{MAX_DATAGRAM, ServerLog, Space};
use crate::World;
use crate::builtins::SimCall;
use crate::world::LoadOptions;

/// The progs' `frag`, `logfrag (self, other)`.
const FRAG: &str = "void(entity killer, entity killed) logfrag = #79; \
                    void() frag = { logfrag(self, other); };";

/// A world of players `a` and `b`, writing its files to `files`.
fn world_with(progs: &Progs<'_>, files: Rc<dyn ServerFiles>, b: &str) -> World {
    let options = LoadOptions {
        files: Files::new(files),
        ..LoadOptions::default()
    };
    let mut world = settled_with(progs, 2, checked_models(), options);
    sign_on(&mut world, progs, first(), "\\name\\a");
    sign_on(&mut world, progs, second(), &format!("\\name\\{b}"));
    drop(world.take_console_output());
    world
}

/// The lines `text` prints run on the host's console.
fn run(world: &mut World, progs: &Progs<'_>, text: &str) -> Vec<String> {
    world.console(text);
    world.console("\n");
    world.execute_console(progs);
    printed(world)
}

/// The lines the world printed on the host's console since the last call.
fn printed(world: &mut World) -> Vec<String> {
    world
        .take_console_output()
        .into_iter()
        .map(|line| String::from_utf8_lossy(&line).into_owned())
        .collect()
}

/// The progs' `frag` of edicts `killer` and `killed`.
fn frag(world: &mut World, progs: &Progs<'_>, killer: usize, killed: usize) {
    let mut call = SimCall::frame(&mut world.machine, progs, &mut world.builtins);
    let killer = call.value_of(killer);
    let killed = call.value_of(killed);
    call.set_global("self", Slot::from_i32(killer));
    call.set_global("other", Slot::from_i32(killed));
    let frag = call.function_named(b"frag");
    call.run(frag).unwrap();
}

/// Buffer `b` up to its size.
fn buffer(log: &ServerLog, b: usize) -> &[u8] {
    let start = b * MAX_DATAGRAM;
    &log.bufs[start..start + log.cursize[b]]
}

fn progs_bytes() -> Vec<u8> {
    quake_world_progs_with("", FRAG)
}

// spec QW-20.1: `logfrag` of two clients adds `\killer\killed\` and a new line to the buffer
// being filled and to the frag log file, where the name's `%%` is one `%`
// spec QW-20.4: `fraglogfile` creates `frag_0.log` under `com_gamedir`
#[test]
fn logfrag_writes_both_names_to_the_buffer_and_the_file() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let files = Rc::new(MemoryFiles::default());
    let mut world = world_with(&progs, files.clone(), "b%%c");
    frag(&mut world, &progs, 1, 2);
    assert_eq!(
        run(&mut world, &progs, "fraglogfile"),
        ["Logging frags to /qw/frag_0.log."]
    );
    frag(&mut world, &progs, 2, 1);
    let log = &world.builtins.quakeworld.log;
    assert_eq!(buffer(log, 1), b"\\a\\b%%c\\\n\\b%%c\\a\\\n\0");
    assert_eq!(buffer(log, 0), b"");
    assert_eq!(files.file("/qw/frag_0.log").unwrap(), b"\\b%c\\a\\\n");
}

// spec QW-20.1: `logfrag` does nothing unless both edicts are clients, 1 to `MAX_CLIENTS`;
// a slot never connected gives an empty name
#[test]
fn logfrag_needs_two_client_edicts() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = world_with(&progs, Rc::new(MemoryFiles::default()), "b");
    frag(&mut world, &progs, 0, 1);
    frag(&mut world, &progs, 1, 0);
    assert_eq!(world.builtins.quakeworld.log.cursize, [0, 0]);
    frag(&mut world, &progs, 1, 3);
    assert_eq!(buffer(&world.builtins.quakeworld.log, 1), b"\\a\\\\\n\0");
}

// spec QW-20.2: a frag that does not fit prints `SZ_GetSpace: overflow` and clears the
// buffer, which then holds the text without its first byte
#[test]
fn a_full_buffer_is_cleared_and_loses_the_first_byte() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = world_with(&progs, Rc::new(MemoryFiles::default()), "b");
    // 7 bytes for the first, 6 for each after: 241 fill 1447 of the 1450 bytes.
    for _ in 0..241 {
        frag(&mut world, &progs, 1, 2);
    }
    assert_eq!(world.builtins.quakeworld.log.cursize[1], MAX_DATAGRAM - 3);
    assert!(printed(&mut world).is_empty());
    frag(&mut world, &progs, 1, 2);
    assert_eq!(printed(&mut world), ["SZ_GetSpace: overflow"]);
    let log = &world.builtins.quakeworld.log;
    assert_eq!(buffer(log, 1), b"a\\b\\\n\0");
    // Its first byte went to buffer 0's last.
    assert_eq!(log.bufs[MAX_DATAGRAM - 1], b'\\');
}

// spec QW-20.2: text goes to an empty buffer with its 0 and over the trailing 0 after; buffer
// 0's overflow writes its first byte before the buffer, which is not kept
#[test]
fn sz_print_writes_over_the_trailing_zero() {
    let mut log = ServerLog {
        logsequence: 2,
        ..ServerLog::default()
    };
    assert_eq!(log.sz_print(b"ab"), Space::Fitted);
    assert_eq!(log.sz_print(b"cd"), Space::Fitted);
    assert_eq!(buffer(&log, 0), b"abcd\0");
    // Text that ends at the buffer's last byte fits.
    log.cursize[0] = MAX_DATAGRAM - 4;
    log.bufs[MAX_DATAGRAM - 5] = 0;
    assert_eq!(log.sz_print(b"abcd"), Space::Fitted);
    assert_eq!(log.bufs[MAX_DATAGRAM - 5..MAX_DATAGRAM], *b"abcd\0");
    log.cursize[0] = MAX_DATAGRAM - 1;
    log.bufs[MAX_DATAGRAM - 2] = 0;
    assert_eq!(log.sz_print(b"xyz"), Space::Overflowed);
    assert_eq!(buffer(&log, 0), b"yz\0");
    assert_eq!(log.bufs[..3], *b"yz\0");
    // An empty buffer with stale bytes is written whole.
    log.cursize[0] = 0;
    assert_eq!(log.sz_print(b"q"), Space::Fitted);
    assert_eq!(buffer(&log, 0), b"q\0");
}

// spec QW-20.3: the buffer being filled is swapped when `LOG_FLUSH` seconds have passed with
// something in it, the other emptied with its bytes left; never for an empty one
#[test]
fn check_swaps_after_ten_minutes_with_a_frag() {
    let mut log = ServerLog::default();
    assert_eq!(log.check(1000.0), None);
    log.sz_print(b"a");
    assert_eq!(log.check(600.0), None);
    log.bufs[0] = b'z';
    assert_eq!(log.check(600.5), Some(2));
    assert_eq!((log.logsequence, log.logtime), (2, 600.5));
    assert_eq!(log.cursize, [0, 2]);
    assert_eq!(log.bufs[0], b'z');
    assert_eq!(log.check(1200.0), None);
    // `LOG_HIGHWATER` is past a buffer's size: only a test can fill a buffer past it.
    log.cursize[0] = super::LOG_HIGHWATER + 1;
    assert_eq!(log.check(600.5), Some(3));
    assert_eq!(log.cursize, [super::LOG_HIGHWATER + 1, 0]);
}

// spec QW-20.3: `SV_Frame` checks the log after the timeouts and prints the new sequence
#[test]
fn the_frame_prints_the_new_sequence() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = world_with(&progs, Rc::new(MemoryFiles::default()), "b");
    frag(&mut world, &progs, 1, 2);
    world.builtins.quakeworld.log.logtime = world.builtins.quakeworld.realtime - 600.5;
    world.builtins.paused = true;
    world.frame(&progs, TIC).unwrap();
    assert_eq!(printed(&mut world), ["beginning fraglog sequence 2"]);
}

// spec QW-20.4: `fraglogfile` closes an open frag log, takes the first file not there, and
// prints `Can't open any logfiles.` when all 1000 are
#[test]
fn fraglogfile_takes_the_first_free_file() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let files = Rc::new(MemoryFiles::default());
    assert_eq!(files.create("/qw/frag_0.log"), Ok(()));
    let mut world = world_with(&progs, files.clone(), "b");
    assert_eq!(
        run(&mut world, &progs, "fraglogfile"),
        ["Logging frags to /qw/frag_1.log."]
    );
    assert_eq!(
        run(&mut world, &progs, "fraglogfile"),
        ["Frag file logging off."]
    );
    frag(&mut world, &progs, 1, 2);
    assert_eq!(files.file("/qw/frag_1.log").unwrap(), b"");
    for i in 2..1000 {
        assert_eq!(files.create(&format!("/qw/frag_{i}.log")), Ok(()));
    }
    assert_eq!(
        run(&mut world, &progs, "fraglogfile"),
        ["Can't open any logfiles."]
    );
    assert_eq!(world.builtins.quakeworld.log.fraglogfile, None);
}

/// Files that cannot be created.
#[derive(Default)]
struct ReadOnly;

impl ServerFiles for ReadOnly {
    fn exists(&self, _path: &str) -> bool {
        false
    }
    fn make_dir(&self, _path: &str) {}
    fn create(&self, _path: &str) -> Result<(), FileRefused> {
        Err(FileRefused)
    }
    fn append(&self, _path: &str, _bytes: &[u8]) {}
    fn rename(&self, _from: &str, _to: &str) -> Result<(), FileRefused> {
        Err(FileRefused)
    }
}

// spec QW-20.4: a frag log that cannot be created is `Can't open any logfiles.`
// spec QW-20.5: a console log that cannot be opened prints `failed.` after its name
#[test]
fn files_that_cannot_be_created_are_refused() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = world_with(&progs, Rc::new(ReadOnly), "b");
    assert_eq!(
        run(&mut world, &progs, "fraglogfile"),
        ["Can't open any logfiles."]
    );
    assert_eq!(
        run(&mut world, &progs, "logfile"),
        ["Logging text to /qw/qconsole.log.", "failed."]
    );
    assert_eq!(world.builtins.quakeworld.log.logfile, None);
}

// spec QW-20.5: `logfile` names the log before opening it, then every console print not
// redirected goes to it too, the last its own `File logging off.`
#[test]
fn logfile_writes_the_console_prints() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let files = Rc::new(MemoryFiles::default());
    let mut world = world_with(&progs, files.clone(), "b");
    assert_eq!(
        run(&mut world, &progs, "logfile"),
        ["Logging text to /qw/qconsole.log."]
    );
    assert_eq!(files.file("/qw/qconsole.log").unwrap(), b"");
    assert_eq!(
        run(&mut world, &progs, "fraglogfile"),
        ["Logging frags to /qw/frag_0.log."]
    );
    SimCall::frame(&mut world.machine, &progs, &mut world.builtins)
        .con_printf(b"said\n")
        .unwrap();
    assert_eq!(
        run(&mut world, &progs, "logfile"),
        ["said", "File logging off."]
    );
    run(&mut world, &progs, "fraglogfile");
    assert_eq!(
        files.file("/qw/qconsole.log").unwrap(),
        b"Logging frags to /qw/frag_0.log.\nsaid\nFile logging off.\n"
    );
}
