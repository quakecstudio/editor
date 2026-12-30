// SPDX-License-Identifier: GPL-3.0-or-later

//! A program of FTEQW's that stops its functions and goes on with them, where the vectors of
//! `docs/spec/vectors/fte-server/programs.qc` cannot show it.

use std::rc::Rc;

use qc_builtins::fte::system::{Host, MemorySystem};
use qc_builtins::fte::threads::Threads;

use super::Running;
use super::host::on_fteqw;
use crate::{EngineProfile, LoadOptions, WorldError};

/// What the builtins are called by.
const BUILTINS: &str = "void(string s, ...) print = #0;\nvoid(float t) sleep = #0;\n\
    float(optional float t) fork = #0;\nvoid() abort = #0;\nvoid(string name) callfunction = #0;\n\
    void(string name, float type, void *at) setwatchpoint = #0;\n\
    __variant(float program, string name, ...) externcall = #0;\n";

/// What runs `call` once the map has loaded.
const TICKER: &str = "void() ticker = { self.think = call; self.nextthink = time + 0.15; };\n";

/// Runs `source`'s `call` once the map has loaded, and then a few frames.
fn play(source: &str) -> Result<Running, WorldError> {
    let options = LoadOptions {
        profile: EngineProfile::Fteqw,
        system: Host::new(Rc::new(MemorySystem::new(b"data", &[]))),
        ..LoadOptions::default()
    };
    let mut run = on_fteqw(&format!("{BUILTINS}{source}{TICKER}"), options);
    run.frames(4, 0.1)?;
    Ok(run)
}

/// What the server printed.
fn console(run: &Running) -> String {
    String::from_utf8_lossy(&run.world.server.console_out).into_owned()
}

// spec FTEVM-18.9: only the run that a builtin started stops
// spec FTEVM-21.2: what the stopped functions covered is as it was
#[test]
fn the_caller_of_a_stopped_function_goes_on() {
    let run = play(
        "void() stops = { local float n = 3; print(\"stops\\n\"); abort(); print(\"never\\n\"); };\n\
         void() call = { local float n = 7; callfunction(\"stops\"); \
         if (n == 7) print(\"goes on\\n\"); };\n",
    )
    .unwrap();
    let text = console(&run);
    assert!(
        text.contains("stops\n") && text.contains("goes on\n"),
        "{text}"
    );
    assert!(!text.contains("never"), "{text}");
}

// spec FTEBI-18.4: the threads end with the level
#[test]
fn a_thread_ends_with_the_level() {
    let mut run = play("void() call = { if (fork(100)) print(\"never\\n\"); };\n").unwrap();
    let threads = |run: &Running| run.world.server.builtins.engine().fte.threads.clone();
    assert_ne!(threads(&run), Threads::default());
    run.world.shut_down_server();
    assert_eq!(threads(&run), Threads::default());
}

// spec FTEVM-22.2: a change that the engine made is said when the next function runs
// spec FTEVM-18.10: a string is watched
#[test]
fn a_watched_word_that_the_engine_changes() {
    let text = console(
        &play(
            "void() thinks = {};\n\
             void() call = { setwatchpoint(\"next\", 2, &self->nextthink); \
             self.think = thinks; self.nextthink = 0.05; };\n",
        )
        .unwrap(),
    );
    assert!(
        text.contains("Watch point hit in call, \"next\" changed from "),
        "{text}"
    );
    assert!(
        text.contains("Watch point \"next\" changed by engine from 0.05 to 0.\n"),
        "{text}"
    );
    let text = console(
        &play(
            "string name;\nvoid() call = { setwatchpoint(\"name\", 1, &name); name = \"new\"; };\n",
        )
        .unwrap(),
    );
    assert!(
        text.contains("Watch point hit in call, \"name\" changed, now set to new.\n"),
        "{text}"
    );
}

// spec FTEBI-19.4: a function there is none of, and no `MissingFunc`
#[test]
fn a_missing_function_ends_the_server() {
    let ended = play("void() call = { externcall(0, \"nothing\"); };\n");
    let error = ended.err().unwrap().to_string();
    assert!(error.contains("Couldn't find function nothing"), "{error}");
}
