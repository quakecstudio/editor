// SPDX-License-Identifier: GPL-3.0-or-later

//! End-to-end host-loop tests (DIFF-3 to DIFF-5, DIFF-8) and the EDICT-8 spawn loop.
//!
//! Each test builds a runnable progs with [`fixture::ProgsBuilder`], runs a scenario through
//! [`run_scenario`], and checks the trace the runner wrote. The spec-citation ratchet
//! (`crates/qs-tests`) holds EDICT-8 and DIFF-3 to DIFF-5 to these tests.

#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::float_cmp,
    reason = "test code: a failed expect, panic or index is a failed test"
)]

use std::path::PathBuf;

use qc_edict::system::SystemDefs;
use qc_trace::{Record, StringValue, Text};
use qc_types::Etype;
use qc_vm::trace::Detail;

use crate::scenario::{Command, Cvar, DIFF_DEFAULT_FRAMETIME, DIFF_DEFAULT_SEED, Scenario};

use super::fixture::{ExtraField, FuncSpec, ProgsBuilder, Stmt};
use super::{Ended, run_scenario};

mod errors;

/// A scenario with the given fields filled in and the rest at their defaults (DIFF-2.2).
fn scenario(map: &str) -> Scenario {
    Scenario {
        progs: PathBuf::from("progs.dat"),
        entities: None,
        map: map.to_owned(),
        maxclients: 1,
        clients: 0,
        submodels: 0,
        frames: 0,
        frametime: DIFF_DEFAULT_FRAMETIME,
        seed: DIFF_DEFAULT_SEED,
        models: Vec::new(),
        cvars: Vec::new(),
        inputs: Vec::new(),
        commands: Vec::new(),
    }
}

/// A progs whose only function is a spawn function named `classname`, a single `DONE`, plus
/// the engine entry points (`StartFrame` and the client functions) as the same empty body, so
/// a frame that calls one does not fail with `NULL function` (EDICT-9.4).
fn progs_with_spawn(classname: &'static str) -> Vec<u8> {
    // Function 1 is the empty body (DONE at statement 1); every entry point points at it.
    let entry = |name: &'static str| FuncSpec {
        name,
        first_statement: 1,
        ..FuncSpec::default()
    };
    ProgsBuilder::default()
        .statement(Stmt::op("DONE", 0, 0, 0))
        .function(entry(classname))
        .function(entry("StartFrame"))
        .function(entry("PlayerPreThink"))
        .function(entry("PlayerPostThink"))
        .function(entry("ClientConnect"))
        .function(entry("PutClientInServer"))
        .function(entry("SetNewParms"))
        .function(entry("ClientDisconnect"))
        .build()
}

/// [`progs_with_spawn`] with a second spawn function named `other`, sharing the empty body.
fn progs_with_spawns(classname: &'static str, other: &'static str) -> Vec<u8> {
    let entry = |name: &'static str| FuncSpec {
        name,
        first_statement: 1,
        ..FuncSpec::default()
    };
    ProgsBuilder::default()
        .statement(Stmt::op("DONE", 0, 0, 0))
        .function(entry(classname))
        .function(entry(other))
        .function(entry("StartFrame"))
        .function(entry("PlayerPreThink"))
        .function(entry("PlayerPostThink"))
        .function(entry("ClientConnect"))
        .function(entry("PutClientInServer"))
        .function(entry("SetNewParms"))
        .function(entry("ClientDisconnect"))
        .build()
}

/// The value `self` is set to in each run record whose change set sets it, in order.
fn self_values(records: &[Record]) -> Vec<u32> {
    let slot = u32::try_from(
        SystemDefs::QUAKE
            .global_by_name("self")
            .expect("a system global")
            .slot,
    )
    .expect("a small slot");
    records
        .iter()
        .filter_map(|r| match r {
            Record::Run { changes, .. } => changes
                .globals()
                .iter()
                .find(|g| g.slot == slot)
                .map(|g| g.bits),
            _ => None,
        })
        .collect()
}

/// The functions `StartFrame`, a spawn function and the client entry points all share one
/// empty body, so a run record names function 1 whatever the entry point.
const EMPTY_BODY_FUNCTION: i32 = 1;

/// Counts the run records in a trace (TRACE-4.1).
fn run_records(records: &[Record]) -> usize {
    records
        .iter()
        .filter(|r| matches!(r, Record::Run { .. }))
        .count()
}

// spec EDICT-8.1: a map starts with the clock at 1 and the time global set to 1.
// spec EDICT-8.6: a spawned entity's function is called with self set to it.
// spec DIFF-3.4: the map's world fields and the EDICT-11.4 globals appear in the first run's
// change set.
// spec DIFF-3.5: each spawn function is a run.
#[test]
fn a_scenario_spawns_an_entity_and_writes_a_trace() {
    let bytes = progs_with_spawn("worldspawn");
    let mut scn = scenario("start");
    scn.frames = 0;
    let entities = b"{\n\"classname\" \"worldspawn\"\n}\n";
    let output = run_scenario(&scn, &bytes, entities).expect("the scenario runs");

    assert_eq!(output.ended, Ended::Normally);
    let records = &output.trace.records;
    // The worldspawn spawn function and the two settle frames' StartFrame are runs: at least
    // the spawn run is present (DIFF-3.5).
    assert!(
        run_records(records) >= 1,
        "the spawn function ran (DIFF-3.5)"
    );
    // The first run record names the spawn function (function 1) and its change set holds the
    // host's map setup: self set to the world's value and time set to 1 (DIFF-3.4, EDICT-8.1).
    let first_run = records
        .iter()
        .find_map(|r| match r {
            Record::Run { function, changes } => Some((*function, changes)),
            _ => None,
        })
        .expect("a run record");
    assert_eq!(first_run.0, EMPTY_BODY_FUNCTION);
    // time (slot 31) is 1.0 in the first run's change set (EDICT-8.1).
    let time = first_run
        .1
        .globals()
        .iter()
        .find(|g| g.slot == 31)
        .expect("time is set");
    assert_eq!(f32::from_bits(time.bits), 1.0);
}

// spec EDICT-8.5, EDICT-8.7: an entity whose classname names no spawn function is freed, not
// spawned, so the next entity's allocation reuses its edict at once.
#[test]
fn an_entity_with_no_spawn_function_is_freed() {
    let bytes = progs_with_spawns("worldspawn", "info_null");
    let mut scn = scenario("test");
    scn.frames = 0;
    // The progs has no "monster_ogre" function: that entity takes edict 1 and is freed, so
    // info_null takes edict 1 again, as it does when nothing comes before it.
    let freed = b"{\n\"classname\" \"worldspawn\"\n}\n{\n\"classname\" \"monster_ogre\"\n}\n\
                  {\n\"classname\" \"info_null\"\n}\n";
    let alone = b"{\n\"classname\" \"worldspawn\"\n}\n{\n\"classname\" \"info_null\"\n}\n";
    let freed = run_scenario(&scn, &bytes, freed).expect("the scenario runs");
    let alone = run_scenario(&scn, &bytes, alone).expect("the scenario runs");
    assert_eq!(freed.ended, Ended::Normally);
    // Two spawn runs, worldspawn and info_null, and the two settle frames: monster_ogre has
    // none (EDICT-8.5).
    assert_eq!(run_records(&freed.trace.records), 4);
    // info_null's spawn run sets self to edict 1, then the settle frames set it to the world.
    let info_null_self = self_values(&alone.trace.records);
    assert!(
        info_null_self.first().is_some_and(|&v| v != 0),
        "{info_null_self:?}"
    );
    assert_eq!(self_values(&freed.trace.records), info_null_self);
}

// spec EDICT-8.4: an entity with SPAWNFLAG_NOT_DEATHMATCH is inhibited when deathmatch is on,
// and spawned when it is off.
#[test]
fn a_deathmatch_entity_is_inhibited_in_deathmatch() {
    let bytes = progs_with_spawns("worldspawn", "item_health");
    // spawnflags 2048 is SPAWNFLAG_NOT_DEATHMATCH.
    let entities =
        b"{\n\"classname\" \"worldspawn\"\n}\n{\n\"classname\" \"item_health\"\n\"spawnflags\" \"2048\"\n}\n";
    let runs = |deathmatch: &[u8]| {
        let mut scn = scenario("test");
        scn.frames = 0;
        scn.cvars = vec![Cvar {
            name: b"deathmatch".to_vec(),
            text: deathmatch.to_vec(),
        }];
        let output = run_scenario(&scn, &bytes, entities).expect("the scenario runs");
        assert_eq!(output.ended, Ended::Normally);
        run_records(&output.trace.records)
    };
    // worldspawn and the two settle frames; item_health's spawn run only with deathmatch off.
    assert_eq!(runs(b"1"), 3);
    assert_eq!(runs(b"0"), 4);
}

// spec EDICT-8.2: a string key is stored as an engine string, which gets a string record
// (TRACE-4.10).
// spec DIFF-3.8: each engine string gets a value outside the string table and a string record.
#[test]
fn a_string_field_makes_an_engine_string_record() {
    // Add a "targetname" string field (slot 91 is a system string field) and set it.
    let bytes = progs_with_spawn("worldspawn");
    let mut scn = scenario("test");
    scn.frames = 0;
    let entities = b"{\n\"classname\" \"worldspawn\"\n\"targetname\" \"start\"\n}\n";
    let output = run_scenario(&scn, &bytes, entities).expect("the scenario runs");
    assert_eq!(output.ended, Ended::Normally);
    // The host makes engine strings for the world model, mapname and the targetname value, each
    // with a string record (TRACE-4.10, DIFF-3.8).
    let strings = output
        .trace
        .records
        .iter()
        .filter(|r| matches!(r, Record::String { .. }))
        .count();
    assert!(
        strings >= 3,
        "world model, mapname and targetname (TRACE-4.10)"
    );
    // The targetname value "start" is among the string records' texts.
    let has_start = output
        .trace
        .records
        .iter()
        .any(|r| matches!(r, Record::String { text, .. } if text.as_bytes() == b"start"));
    assert!(has_start, "the targetname engine string holds 'start'");
}

// spec DIFF-5.1: a server frame sets the frametime global.
// spec DIFF-5.3: a physics frame runs StartFrame with self and other set to the world.
#[test]
fn a_server_frame_runs_startframe_and_sets_frametime() {
    let bytes = progs_with_spawn("worldspawn");
    let mut scn = scenario("test");
    scn.frames = 1;
    scn.frametime = 0.1;
    let entities = b"{\n\"classname\" \"worldspawn\"\n}\n";
    let output = run_scenario(&scn, &bytes, entities).expect("the scenario runs");
    assert_eq!(output.ended, Ended::Normally);
    // Across the settle frames and the one server frame, StartFrame runs 3 times (2 settle +
    // 1 frame), plus the one spawn run: at least 4 runs (DIFF-3.6, DIFF-5.3).
    assert!(run_records(&output.trace.records) >= 4);
    // The server frame set frametime (slot 32) to 0.1 (DIFF-5.1); find a run record whose
    // change set lists slot 32.
    let set_frametime = output.trace.records.iter().any(|r| {
        matches!(r, Record::Run { changes, .. }
            if changes.globals().iter().any(|g| g.slot == 32 && f32::from_bits(g.bits) == 0.1))
    });
    assert!(
        set_frametime,
        "the server frame set frametime to 0.1 (DIFF-5.1)"
    );
}

// spec DIFF-4.1: a client that enters runs SetNewParms, ClientConnect and PutClientInServer,
// and is given colormap, team and the netname engine string "player".
#[test]
fn a_client_enters_and_gets_a_netname() {
    let bytes = progs_with_spawn("worldspawn");
    let mut scn = scenario("test");
    scn.maxclients = 1;
    scn.clients = 1;
    scn.frames = 0;
    let entities = b"{\n\"classname\" \"worldspawn\"\n}\n";
    let output = run_scenario(&scn, &bytes, entities).expect("the scenario runs");
    assert_eq!(output.ended, Ended::Normally);
    // The client's netname is an engine string "player" (DIFF-4.1).
    let has_player =
        output.trace.records.iter().any(
            |r| matches!(r, Record::String { text, .. } if text.as_bytes() == super::CLIENT_NAME),
        );
    assert!(has_player, "the client's netname engine string is 'player'");
    // SetNewParms, ClientConnect and PutClientInServer each ran (DIFF-4.1): with the clients,
    // the run count grows beyond the settle frames and the spawn.
    assert!(run_records(&output.trace.records) >= 6);
}

/// [`progs_with_spawn`] for a worldspawn, with `SV_ParseClientCommand` as function
/// [`PARSE_FUNCTION`], a body of its own.
fn progs_with_parse_command() -> Vec<u8> {
    let entry = |name: &'static str, first_statement| FuncSpec {
        name,
        first_statement,
        ..FuncSpec::default()
    };
    ProgsBuilder::default()
        .statement(Stmt::op("DONE", 0, 0, 0))
        .statement(Stmt::op("DONE", 0, 0, 0))
        .function(entry("worldspawn", 1))
        .function(entry("SV_ParseClientCommand", 2))
        .function(entry("StartFrame", 1))
        .function(entry("PlayerPreThink", 1))
        .function(entry("PlayerPostThink", 1))
        .function(entry("ClientConnect", 1))
        .function(entry("PutClientInServer", 1))
        .function(entry("SetNewParms", 1))
        .function(entry("ClientDisconnect", 1))
        .build()
}

/// `SV_ParseClientCommand`'s function index in [`progs_with_parse_command`].
const PARSE_FUNCTION: i32 = 2;

/// Two clients, three frames and the command lines `commands` of (frame, edict, text).
fn command_scenario(commands: &[(u32, u32, &str)]) -> Scenario {
    let mut scn = scenario("test");
    scn.maxclients = 2;
    scn.clients = 2;
    scn.frames = 3;
    scn.commands = commands
        .iter()
        .map(|&(frame, edict, text)| Command {
            frame,
            edict,
            text: text.as_bytes().to_vec(),
        })
        .collect();
    scn
}

// spec DIFF-4.4: a command runs SV_ParseClientCommand with PARM0 an engine string of it, time
// the clock and self the client, in file order; one starting spawn, begin or prespawn in any
// case runs nothing
#[test]
fn a_command_runs_the_progs_parser() {
    let scn = command_scenario(&[
        (2, 1, "say hi"),
        (2, 2, "SPAWN now"),
        (3, 1, "Begin"),
        (3, 2, "prespawnx"),
        (3, 1, "spaw"),
        (3, 2, "begi"),
    ]);
    let entities = b"{\n\"classname\" \"worldspawn\"\n}\n";
    let output = run_scenario(&scn, &progs_with_parse_command(), entities).expect("runs");
    assert_eq!(output.ended, Ended::Normally);
    let records = &output.trace.records;
    let slot = |name: &str| {
        u32::try_from(
            SystemDefs::QUAKE
                .global_by_name(name)
                .expect("a system global")
                .slot,
        )
        .expect("small")
    };
    let runs: Vec<_> = records
        .iter()
        .enumerate()
        .filter_map(|(at, r)| match r {
            Record::Run { function, changes } if *function == PARSE_FUNCTION => {
                let global = |slot: u32| {
                    changes
                        .globals()
                        .iter()
                        .find(|g| g.slot == slot)
                        .map(|g| g.bits)
                };
                Some((at, global(4), global(slot("self")), global(slot("time"))))
            }
            _ => None,
        })
        .collect();
    assert_eq!(runs.len(), 3, "say hi, spaw and begi: {runs:?}");
    let texts: Vec<Vec<u8>> = runs
        .iter()
        .map(|&(at, parm0, _, _)| {
            let parm0 = parm0.expect("PARM0 set");
            records[..at]
                .iter()
                .rev()
                .find_map(|r| match r {
                    Record::String { value, text } if *value == parm0 => {
                        Some(text.as_bytes().to_vec())
                    }
                    _ => None,
                })
                .expect("PARM0 is an engine string")
        })
        .collect();
    assert_eq!(
        texts,
        [b"say hi".to_vec(), b"spaw".to_vec(), b"begi".to_vec()]
    );
    // Each frame's physics leaves self at the last client, edict 2, so each command's self is
    // a change: edict 1, edict 1 again in frame 3, then edict 2, whose value is twice edict 1's.
    let selves: Vec<_> = runs.iter().map(|r| r.2).collect();
    let one = selves[0].expect("self set to edict 1");
    assert_ne!(one, 0);
    assert_eq!(selves, [Some(one), Some(one), Some(2 * one)]);
    // Frame 2 starts with the clock at 1.0 + 0.1 * 2 + 0.1: the time the frame's StartFrame
    // then sees.
    let frame_2 = f32::from_bits(runs[0].3.expect("time set"));
    assert!((frame_2 - 1.3).abs() < 1e-6, "{frame_2}");
}

// spec DIFF-4.4: an error in SV_ParseClientCommand ends the scenario as an error in a frame
// does, with no frame after it
#[test]
fn a_failing_command_ends_the_scenario() {
    let entry = |name: &'static str, first_statement| FuncSpec {
        name,
        first_statement,
        ..FuncSpec::default()
    };
    // The parser calls function 0, the null function, from global 0 (VM-14.6).
    let bytes = ProgsBuilder::default()
        .statement(Stmt::op("DONE", 0, 0, 0))
        .statement(Stmt::op("CALL0", 0, 0, 0))
        .function(entry("worldspawn", 1))
        .function(entry("SV_ParseClientCommand", 2))
        .function(entry("StartFrame", 1))
        .function(entry("PlayerPreThink", 1))
        .function(entry("PlayerPostThink", 1))
        .function(entry("ClientConnect", 1))
        .function(entry("PutClientInServer", 1))
        .function(entry("SetNewParms", 1))
        .function(entry("ClientDisconnect", 1))
        .build();
    let entities = b"{\n\"classname\" \"worldspawn\"\n}\n";
    let output =
        run_scenario(&command_scenario(&[(2, 1, "say hi")]), &bytes, entities).expect("runs");
    assert_eq!(output.ended, Ended::Error);
    let frames_run = output
        .trace
        .records
        .iter()
        .filter(|r| matches!(r, Record::Run { function, .. } if *function == 3))
        .count();
    assert_eq!(
        frames_run, 3,
        "StartFrame of the two settle frames and frame 1, not frame 2's"
    );
}

// spec DIFF-4.4: a progs without SV_ParseClientCommand runs nothing for a command
#[test]
fn a_command_without_the_parser_runs_nothing() {
    let scn = command_scenario(&[(1, 1, "say hi")]);
    let entities = b"{\n\"classname\" \"worldspawn\"\n}\n";
    let with = run_scenario(&scn, &progs_with_spawn("worldspawn"), entities).expect("runs");
    let without = run_scenario(
        &command_scenario(&[]),
        &progs_with_spawn("worldspawn"),
        entities,
    )
    .expect("runs");
    assert_eq!(with.trace.records, without.trace.records);
}

// spec DIFF-2.4: a cvar line for one of the four settings replaces its text, a line for any
// other name makes a setting of that name, and a later line for a name replaces an earlier one
#[test]
fn cvar_lines_make_and_replace_settings() {
    let mut scn = scenario("test");
    scn.cvars = [("skill", "3"), ("scratch3", "2"), ("scratch3", "4")]
        .iter()
        .map(|&(name, text)| Cvar {
            name: name.as_bytes().to_vec(),
            text: text.as_bytes().to_vec(),
        })
        .collect();
    let bytes = progs_with_spawn("worldspawn");
    let progs = qc_progs::Progs::read(&bytes).expect("a progs");
    let host = super::Host::new(
        &scn,
        &progs,
        qc_progs::GameProfile::default(),
        Detail::Changes,
    )
    .expect("a host");
    let cvars = &host.builtins.engine().cvars;
    assert_eq!(cvars.text("skill"), Some("3"));
    assert_eq!(cvars.text("scratch3"), Some("4"));
    assert_eq!(cvars.text("deathmatch"), Some("0"));
    assert_eq!(cvars.text("other"), None);
}

// spec DIFF-3.1: a progs that cannot back an edict store ends the scenario before the trace.
#[test]
fn a_progs_refused_writes_no_trace() {
    // A progs with too few globals cannot hold the system globals (EDICT-2.4); the builder
    // always makes a valid one, so build one and truncate its global count in the header.
    let mut bytes = progs_with_spawn("worldspawn");
    // numglobals is header word 13; set it to 10, below the 92 the system globals need.
    bytes[13 * 4..13 * 4 + 4].copy_from_slice(&10_i32.to_le_bytes());
    let scn = scenario("test");
    let entities = b"{\n\"classname\" \"worldspawn\"\n}\n";
    let result = run_scenario(&scn, &bytes, entities);
    assert!(
        result.is_err(),
        "a refused progs writes no trace (DIFF-3.1)"
    );
}

// spec EDICT-8.8: text that is not `{` where an entity should start ends the scenario.
#[test]
fn a_bad_entity_lump_ends_the_scenario() {
    let bytes = progs_with_spawn("worldspawn");
    let scn = scenario("test");
    // A lump that starts with a word, not `{`, is ED_LoadFromFile: found <token> when
    // expecting { (EDICT-8.8); loading fails, so the scenario ends with an error trace.
    let entities = b"notbrace\n";
    let output = run_scenario(&scn, &bytes, entities).expect("the run is attempted");
    assert_eq!(output.ended, Ended::Error);
}

// spec DIFF-3.6: the server runs two settle frames of 0.1 seconds after the map loads.
// spec EDICT-8.9: the two settle frames run without setting the frametime global.
#[test]
fn the_settle_frames_run_startframe_twice() {
    let bytes = progs_with_spawn("worldspawn");
    let mut scn = scenario("test");
    scn.frames = 0;
    let entities = b"{\n\"classname\" \"worldspawn\"\n}\n";
    let output = run_scenario(&scn, &bytes, entities).expect("the scenario runs");
    // One spawn run plus two settle StartFrame runs (DIFF-3.6): three runs total.
    assert_eq!(run_records(&output.trace.records), 3);
    // EDICT-8.9: with no server frames, frametime (slot 32) is never set: the settle frames do
    // not write it.
    let set_frametime = output.trace.records.iter().any(|r| {
        r.changes()
            .is_some_and(|c| c.globals().iter().any(|g| g.slot == 32))
    });
    assert!(
        !set_frametime,
        "the settle frames do not set frametime (EDICT-8.9)"
    );
}

// A progs with an extra float field proves the EDICT-8.2 atof conversion writes the field: a
// spawn function is not needed, only that loading succeeds with the key applied.
// spec EDICT-8.2: a key that names no field is ignored.
#[test]
fn an_unknown_key_is_ignored() {
    let bytes = ProgsBuilder::default()
        .statement(Stmt::op("DONE", 0, 0, 0))
        .function(FuncSpec {
            name: "worldspawn",
            first_statement: 1,
            ..FuncSpec::default()
        })
        .function(FuncSpec {
            name: "StartFrame",
            first_statement: 1,
            ..FuncSpec::default()
        })
        .extra_field(ExtraField {
            name: "custom",
            slot: 105,
            etype: Etype::Float,
        })
        .build();
    let mut scn = scenario("test");
    scn.frames = 0;
    // "nosuchfield" is unknown and ignored; "custom" is applied (EDICT-8.2).
    let with_unknown =
        b"{\n\"classname\" \"worldspawn\"\n\"nosuchfield\" \"7\"\n\"custom\" \"3\"\n}\n";
    let without = b"{\n\"classname\" \"worldspawn\"\n\"custom\" \"3\"\n}\n";
    let first_run = |entities: &[u8]| {
        let output = run_scenario(&scn, &bytes, entities).expect("the scenario runs");
        assert_eq!(output.ended, Ended::Normally);
        let Some(changes) = output.trace.records.iter().find_map(|r| match r {
            Record::Run { changes, .. } => Some(changes.clone()),
            _ => None,
        }) else {
            panic!("a spawn run");
        };
        changes
    };
    let changes = first_run(with_unknown);
    // The unknown key wrote nothing: the spawn run's changes are those of the same entity
    // without it, field for field and global for global.
    assert_eq!(changes, first_run(without));
    let custom: Vec<(u32, u32)> = changes
        .fields()
        .iter()
        .filter(|f| f.edict == 0 && f.field == 105)
        .map(|f| (f.field, f.bits))
        .collect();
    assert_eq!(custom, [(105, 3.0_f32.to_bits())]);
}

/// A progs whose `worldspawn` calls `ftos` four times: on 0, on 0 again, on `time` (1 at
/// spawn, EDICT-8.1) and on 0 from slot 100, so the temp buffer's text goes `0`, `0`, `1`, `0`
/// (BUILTIN-7.4). `ftos` is
/// builtin 26 under the name of the system function global `SetChangeParms`, whose slot the
/// builder fills with its index and which a scenario that ends normally never runs (DIFF-3.7).
fn progs_calling_ftos() -> Vec<u8> {
    let ftos_slot = i16::try_from(
        SystemDefs::QUAKE
            .global_by_name("SetChangeParms")
            .expect("a system global")
            .slot,
    )
    .expect("a small slot");
    ProgsBuilder::default()
        .statement(Stmt::op("DONE", 0, 0, 0))
        .statement(Stmt::op("CALL1", ftos_slot, 0, 0))
        .statement(Stmt::op("CALL1", ftos_slot, 0, 0))
        .statement(Stmt::op("STORE_F", 31, 4, 0))
        .statement(Stmt::op("CALL1", ftos_slot, 0, 0))
        .statement(Stmt::op("STORE_F", 100, 4, 0))
        .statement(Stmt::op("CALL1", ftos_slot, 0, 0))
        .statement(Stmt::op("DONE", 0, 0, 0))
        .function(FuncSpec {
            name: "worldspawn",
            first_statement: 2,
            ..FuncSpec::default()
        })
        .function(FuncSpec {
            name: "SetChangeParms",
            first_statement: -26,
            ..FuncSpec::default()
        })
        .function(FuncSpec {
            name: "StartFrame",
            first_statement: 1,
            ..FuncSpec::default()
        })
        .build()
}

/// The index of the first step record of `statement`.
fn step_index(records: &[Record], statement: i32) -> usize {
    records
        .iter()
        .position(|r| matches!(r, Record::Step(step) if step.statement == statement))
        .expect("the statement ran")
}

/// The indices of the string records holding `text`.
fn string_records(records: &[Record], text: &[u8]) -> Vec<usize> {
    records
        .iter()
        .enumerate()
        .filter(|(_, r)| matches!(r, Record::String { text: t, .. } if t.as_bytes() == text))
        .map(|(i, _)| i)
        .collect()
}

// spec DIFF-3.9: a builtin that sets an engine string's text writes a string record before the
// CALL's step record, whose change set first shows the value; the same text again writes none.
#[test]
fn ftos_writes_a_string_record_before_its_call() {
    let bytes = progs_calling_ftos();
    let mut scn = scenario("test");
    scn.frames = 0;
    let entities = b"{\n\"classname\" \"worldspawn\"\n}\n";
    let output = run_scenario(&scn, &bytes, entities).expect("the scenario runs");
    assert_eq!(output.ended, Ended::Normally);
    let trace = &output.trace;
    let records = &trace.records;

    // The first CALL writes "0": its string record comes before the step record (TRACE-4.10),
    // and the second CALL, setting "0" again, writes none.
    let first_call = step_index(records, 2);
    let zero = string_records(records, b"0");
    assert_eq!(
        zero.len(),
        2,
        "\"0\" is written for the first and the fourth CALL only"
    );
    assert!(zero[0] < first_call);
    assert!(step_index(records, 3) < string_records(records, b"1")[0]);
    // OFS_RETURN at the CALL reads as the engine string "0" through the trace (TRACE-7.3).
    let ret = records[first_call]
        .changes()
        .expect("a step record")
        .globals()
        .iter()
        .find(|g| g.slot == 1)
        .expect("ftos writes OFS_RETURN")
        .bits;
    let zero_text = Text::new(b"0".to_vec()).expect("a text");
    assert_eq!(
        trace.string_value(first_call + 1, ret),
        StringValue::Engine(&zero_text)
    );

    // The third CALL changes the text to "1": a new record after the STORE_F and before it.
    let store = step_index(records, 4);
    let third_call = step_index(records, 5);
    let one = string_records(records, b"1");
    assert_eq!(one.len(), 1);
    assert!(store < one[0] && one[0] < third_call);

    // The fourth CALL changes it back to "0": a record again, between the STORE_F and it.
    assert!(step_index(records, 6) < zero[1] && zero[1] < step_index(records, 7));
}
