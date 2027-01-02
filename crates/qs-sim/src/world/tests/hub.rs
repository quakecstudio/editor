// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's level states (H2-16): a level written as `SaveGamestate` writes it and read
//! back into a newly spawned one, and the clients brought from the level left.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::string_slice,
    reason = "test code: a failed unwrap or index is a failed test; the text sliced is ASCII"
)]

use qc_builtins::engine_state::Precache;
use qc_edict::system::SystemDefs;
use qc_progs::{Engine, Game, GameProfile, H2_PROGS_V112_CRC, Progs, ReadOptions};
use qc_types::{PROGS_OFS_PARM0, Slot};
use qc_vm::InProgram;
use qc_vm::convert::double_to_float;
use qs_bytes::stdio::format_f;
use qs_vfs::MissionPack;
use std::collections::BTreeMap;

use super::hexen2::{FIRST, H2_BUILTINS, hexen2_ledge, hexen2_run, hexen2_with};
use super::{P, Running, compile_hexen2, compile_hexen2_as, entity, ledge, player, running_from};
use crate::world::hub::{
    Arrival, GamestateScope, Hexen2Save, Hub, ObjectiveMasks, RestoreMode, SaveStamp, SavedLevel,
};
use crate::world::state::RawState;
use crate::world::{HostCommand, RestartFrom, SaveError};
use crate::{ClientId, LoadOptions};

/// What these tests' levels run: a world named `Hub`, a `thing` whose `health` a think
/// counts up, and `ClientReEnter`, which keeps `parm1` in the player's `max_health`.
const SOURCE: &str = "void() worldspawn = { self.netname = \"Hub\"; };\n\
    void() tick = { self.health = self.health + 1; self.nextthink = time + 0.1; };\n\
    void() thing = { self.think = tick; self.nextthink = time + 0.1; };\n\
    void() ClientReEnter = { self.max_health = parm1; self.armorvalue = self.armorvalue + 1; };\n\
    void() PutClientInServer = { self.health = 100; };\n";

/// A stamp for the comment.
fn stamp() -> SaveStamp {
    SaveStamp::new(1, 2, 2026, 10, 30)
}

/// The progs bytes `run` runs, read.
fn progs(bytes: &[u8]) -> Progs<'_> {
    Progs::read_with(bytes, ReadOptions::UNCHECKED).unwrap()
}

/// A level with one `thing`, its player in the game.
fn level() -> Running {
    let mut run = hexen2_run(SOURCE, &entity("thing", "0 0 64", ""));
    run.connect();
    run
}

/// `run`'s state for `scope`.
fn saved(run: &mut Running, scope: GamestateScope<'_>) -> String {
    let bytes = run.progs.clone();
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let text = run.world.save_gamestate(&progs, scope).unwrap();
    String::from_utf8(text).unwrap()
}

// spec H2-16.2: the version, the comment, skill, map and time, 64 light styles, the effects,
// -1 and the globals, then each edict from 1
#[test]
fn hexen2_level_state_layout() {
    let mut run = level();
    let text = saved(&mut run, GamestateScope::Level(&stamp()));
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "5");
    assert_eq!(lines[1], "Hub__________________01/02/2026_10:30__");
    assert_eq!(lines[2], "1.000000");
    assert_eq!(lines[3], "test");
    assert_eq!(lines[4], format!("{:.6}", run.world.time()));
    assert!(lines[5..5 + 64].iter().all(|style| *style == "m"));
    assert_eq!(lines[69], "Effects: 0");
    assert_eq!(lines[70], "-1");
    assert_eq!(lines[71], "{");
    let edicts = text.split("}\n").skip(1);
    let numbers: Vec<&str> = edicts.filter_map(|block| block.lines().next()).collect();
    let expected: Vec<String> = (1..run.world.num_edicts()).map(|n| n.to_string()).collect();
    assert_eq!(numbers, expected);
}

/// What [`marked`] spawns: a `marks` that frees an edict it points at and keeps a global at
/// it, sets a field whose name ends `_b` and one ending `_x`, a
/// long string and a model by the wrong index; a `stray` whose model is not precached; and a
/// `ghost` not saved. The thing's `goalentity` is set past the last edict.
const MARKED: &str = "entity kept;\n\
    .float a_x; .float a_b; .string long;\n\
    void(entity e) remove = #15;\n\
    void() marks = { local entity e; e = spawn(); self.enemy = e; kept = e; remove(e); \
    self.a_x = 1; self.a_b = 2; \
    self.long = \"LONG\"; self.model = \"maps/test.bsp\"; self.modelindex = 5; };\n\
    void() stray = { self.model = \"progs/none.mdl\"; self.modelindex = 7; };\n\
    void() ghost = { self.flags = 1048576; };\n";

/// The edict of [`MARKED`]'s `marks`, after the ghost and the stray: last, so that nothing
/// spawned after it takes the edict it frees.
const MARKS: usize = FIRST + 2;

/// A level of [`SOURCE`] and [`MARKED`], whose `long` is 600 bytes.
fn marked() -> Running {
    let long = "x".repeat(600);
    let source = format!("{SOURCE}{}", MARKED.replace("LONG", &long));
    let entities = [
        entity("ghost", "0 0 64", ""),
        entity("stray", "0 0 64", ""),
        entity("marks", "0 0 64", ""),
    ]
    .concat();
    let mut run = hexen2_run(&source, &entities);
    run.connect();
    // An entity value past the last edict in use.
    let past = run.edict_size() * (run.num_edicts() + 5);
    let slot = run.world.field_slot("goalentity").unwrap();
    run.world.set_field(MARKS, slot, Slot::from_i32(past));
    run
}

/// The block of edict `n` in a level state's `text`.
fn block(text: &str, n: usize) -> String {
    let start = text.find(&format!("\n{n}\n{{")).unwrap();
    let rest = &text[start + 1..];
    rest[..rest.find("}\n").unwrap() + 1].to_owned()
}

// spec H2-16.3: an entity field at a freed edict or past num_edicts writes 0, a global at a
// freed one its number; only `_x`, `_y` and `_z` names are passed over; a value is cut to
// 511 bytes
#[test]
fn hexen2_level_state_values() {
    let mut run = marked();
    let text = saved(&mut run, GamestateScope::Level(&stamp()));
    let thing = block(&text, MARKS);
    assert!(thing.contains("\"enemy\" \"0\"\n"), "{thing}");
    assert!(thing.contains("\"goalentity\" \"0\"\n"), "{thing}");
    assert!(thing.contains("\"a_b\" \"2.000000\"\n"), "{thing}");
    assert!(!thing.contains("a_x"), "{thing}");
    let long = format!("\"long\" \"{}\"\n", "x".repeat(511));
    assert!(thing.contains(&long), "{thing}");
    let freed = run.world.entity_field(MARKS, "enemy");
    let freed = run
        .world
        .machine
        .edicts()
        .num_for_edict(qc_types::EntityRef::from_bits(freed))
        .unwrap();
    assert!(
        text.contains(&format!("\"kept\" \"{}\"\n", freed.index())),
        "{text}"
    );
}

// spec H2-16.2: an edict flagged FL_ARCHIVE_OVERRIDE is not written; the clients' state is the
// version and each active client's edict
#[test]
fn hexen2_level_state_skips_and_clients() {
    let mut run = marked();
    let text = saved(&mut run, GamestateScope::Level(&stamp()));
    assert!(!text.contains(&format!("\n{FIRST}\n{{")), "{text}");
    assert!(text.contains(&format!("\n{MARKS}\n{{")), "{text}");
    let clients = saved(&mut run, GamestateScope::Clients);
    assert!(clients.starts_with("5\n1\n{\n"), "{clients}");
    assert_eq!(clients.matches('{').count(), 1);
    run.world.set_float_field(P, "flags", 1_048_576.0);
    assert_eq!(saved(&mut run, GamestateScope::Clients), "5\n");
}

/// A new level of the same map at `startspot`, carrying `carried` serverflags 4 and the host
/// state with its hub, before anyone has entered.
fn next_level(source: &str, entities: &str, from: &mut Running) -> Running {
    let bytes = from.progs.clone();
    let progs = progs(&bytes);
    from.world.set_global("serverflags", Slot::from_f32(4.0));
    let carried = from.world.save_spawn_parms(&progs).unwrap();
    let options = LoadOptions {
        startspot: Some("spot".to_owned()),
        carried: Some(carried),
        host: Some(from.world.host_state()),
        ..LoadOptions::default()
    };
    hexen2_with(&hexen2_ledge(), source, entities, Vec::new(), options)
}

/// The float global `name`.
fn float_global(run: &Running, name: &str) -> f32 {
    let slot = run.world.defs().global_by_name(name).unwrap().slot;
    run.world
        .machine
        .global(i32::try_from(slot).unwrap())
        .unwrap()
        .as_f32()
}

/// The text of the string global `name`.
fn string_global(run: &Running, name: &str) -> Vec<u8> {
    let progs = progs(&run.progs);
    let slot = run
        .world
        .defs()
        .global_by_name(name)
        .map(|var| i32::try_from(var.slot).unwrap())
        .unwrap();
    let value = run.world.machine.global(slot).unwrap();
    run.world.string_value(&progs, value).unwrap()
}

// spec H2-16.1: the start spot is the progs' `startspot`, and put back after the globals are
// read
// spec H2-16.4: changelevel2's restore reads the styles, effects, globals and edicts, then
// sets the time, pauses and puts back serverflags; it marks no stats restored
#[test]
fn hexen2_level_state_restores_a_level() {
    let entities = entity("thing", "0 0 64", "");
    let mut first = level();
    first.frames(5, 0.1).unwrap();
    let health = first.world.float(FIRST, "health");
    assert!(health > 0.0);
    let text = saved(&mut first, GamestateScope::Level(&stamp()));
    let mut next = next_level(SOURCE, &entities, &mut first);
    assert_eq!(string_global(&next, "startspot"), b"spot");
    next.world.set_global("serverflags", Slot::from_f32(9.0));
    let bytes = next.progs.clone();
    let state = SavedLevel::read(text.as_bytes()).unwrap();
    assert_eq!((state.skill, state.map.as_str()), (1.0, "test"));
    next.world
        .restore_level(&progs(&bytes), &state, RestoreMode::Changelevel)
        .unwrap();
    assert_eq!(next.world.float(FIRST, "health"), health);
    assert_eq!(next.world.time(), f64::from(state.time));
    assert!(next.world.server.paused);
    assert_eq!(float_global(&next, "serverflags"), 4.0);
    assert_eq!(string_global(&next, "startspot"), b"spot");
    assert_eq!(next.world.float(FIRST, "stats_restored"), 0.0);
}

// spec H2-16.4: a saved game's or a restart's restore marks every edict read stats_restored;
// a block with no pair frees its edict and leaves its fields; one past num_edicts grows it;
// a model index is found again from the model, 0 for one not precached
#[test]
fn hexen2_level_state_restores_edicts() {
    let mut first = marked();
    let text = saved(&mut first, GamestateScope::Level(&stamp()));
    let entities = [entity("thing", "0 0 64", ""), entity("thing", "0 0 64", "")].concat();
    let mut next = next_level(SOURCE, &entities, &mut first);
    let state = SavedLevel::read(text.as_bytes()).unwrap();
    let before = next.world.num_edicts();
    let bytes = next.progs.clone();
    next.world
        .restore_level(&progs(&bytes), &state, RestoreMode::Loadgame)
        .unwrap();
    assert_eq!(next.world.time(), f64::from(state.time));
    assert!(!next.world.server.paused);
    assert_eq!(next.world.float(MARKS, "stats_restored"), 1.0);
    assert_eq!(next.world.float(MARKS, "modelindex"), 1.0);
    // The ghost was not saved: the next level's first thing stays.
    assert!(next.world.in_use(FIRST));
    assert_eq!(next.world.float(FIRST, "stats_restored"), 0.0);
    assert_eq!(next.world.float(FIRST + 1, "modelindex"), 0.0);
    // The edict marks freed is free, its nextthink as the clear left it.
    let freed = first.world.machine.edicts();
    let freed = freed
        .num_for_edict(qc_types::EntityRef::from_bits(
            first.world.entity_field(MARKS, "enemy"),
        ))
        .unwrap()
        .index();
    assert!(!next.world.in_use(freed));
    assert_eq!(next.world.float(freed, "nextthink"), 0.0);
    assert_eq!(next.world.float(freed, "stats_restored"), 1.0);
    // Marks grew num_edicts past the two things; the free edict after it did not.
    assert_eq!(before, FIRST + 2);
    assert_eq!(next.world.num_edicts(), MARKS + 1);
    let mut restart = next_level(SOURCE, &entities, &mut first);
    restart.world.set_global("serverflags", Slot::from_f32(9.0));
    restart
        .world
        .restore_level(&progs(&bytes), &state, RestoreMode::Restart)
        .unwrap();
    assert_eq!(float_global(&restart, "serverflags"), 4.0);
    assert!(!restart.world.server.paused);
}

/// `first` left for another level of its unit with `changelevel2`, as the progs ask: the
/// level and its clients kept in the hub.
fn leave_unit(first: &mut Running) {
    let bytes = first.progs.clone();
    first.world.server.builtins.engine_mut().changelevel_issued = true;
    first
        .world
        .save_unit_level(&progs(&bytes), &stamp())
        .unwrap();
    first.world.save_leaving_clients(&progs(&bytes)).unwrap();
}

/// The float in `PARM0`, `ClientReEnter`'s `time_diff`.
fn parm0(run: &Running) -> f32 {
    let value = run.world.machine.global(i32::from(PROGS_OFS_PARM0));
    value.unwrap().as_f32()
}

// spec H2-16.5: RestoreClients reads the clients back marked stats_restored, then runs
// ClientReEnter for each active client with its parms and PARM0 the time since, and writes
// the clients again
// spec H2-16.7: a client entering a level it arrived at is restored before it spawns, so
// PutClientInServer does not run; with no level kept the time since is the new level's time
// less the time the last was left at
#[test]
fn hexen2_restore_clients() {
    let mut first = level();
    first.frames(3, 0.1).unwrap();
    first.world.set_float_field(P, "health", 33.0);
    leave_unit(&mut first);
    let left_at = first.world.time();
    let mut next = next_level(SOURCE, &entity("thing", "0 0 64", ""), &mut first);
    let bytes = next.progs.clone();
    next.world
        .arrive(&progs(&bytes), None, Arrival::Unit)
        .unwrap();
    let time_diff = next.world.time() - left_at;
    next.connect();
    assert_eq!(next.world.float(P, "health"), 33.0, "no PutClientInServer");
    assert_eq!(next.world.float(P, "stats_restored"), 1.0);
    assert_eq!(next.world.float(P, "armorvalue"), 1.0);
    assert_eq!(next.world.float(P, "team"), 1.0);
    assert_eq!(parm0(&next), double_to_float(time_diff));
    assert!(time_diff < 0.0, "the new level's time is before the last's");
    // The clients were written again: a restart restores them as they entered.
    next.frames(2, 0.1).unwrap();
    next.world.set_float_field(P, "health", 5.0);
    let mut again = next_level(SOURCE, &entity("thing", "0 0 64", ""), &mut next);
    again
        .world
        .arrive(&progs(&bytes), None, Arrival::Restore)
        .unwrap();
    again.connect();
    assert_eq!(again.world.float(P, "health"), 33.0);
    assert_eq!(again.world.float(P, "armorvalue"), 2.0);
}

// spec H2-16.7: changelevel2 back to a kept level restores it and then its clients, the time
// since its own time less the time the last level was left at; restart restore's is 0; the
// clients are kept only when the progs asked for the change
#[test]
fn hexen2_arrive_at_a_kept_level() {
    let entities = entity("thing", "0 0 64", "");
    let mut first = level();
    first.frames(5, 0.1).unwrap();
    let health = first.world.float(FIRST, "health");
    first.world.set_float_field(P, "health", 40.0);
    leave_unit(&mut first);
    let left_at = first.world.time();
    let host = first.world.host_state();
    let text = host.saved_level("test").unwrap();
    let state = SavedLevel::read(text).unwrap();
    assert_eq!(host.saved_level("other"), None);
    for (arrival, time_diff) in [
        (Arrival::Unit, f64::from(state.time) - left_at),
        (Arrival::Restore, 0.0),
    ] {
        let mut next = next_level(SOURCE, &entities, &mut first);
        let bytes = next.progs.clone();
        next.world
            .arrive(&progs(&bytes), Some(&state), arrival)
            .unwrap();
        assert_eq!(next.world.float(FIRST, "health"), health);
        assert_eq!(next.world.server.paused, arrival == Arrival::Unit);
        next.connect();
        assert_eq!(next.world.float(P, "health"), 40.0);
        assert_eq!(parm0(&next), double_to_float(time_diff));
    }
    // A changelevel2 typed at the console keeps the level but not the clients.
    let mut typed = level();
    let bytes = typed.progs.clone();
    typed
        .world
        .save_unit_level(&progs(&bytes), &stamp())
        .unwrap();
    typed.world.save_leaving_clients(&progs(&bytes)).unwrap();
    let mut next = next_level(SOURCE, &entities, &mut typed);
    next.world
        .arrive(&progs(&bytes), None, Arrival::Unit)
        .unwrap();
    next.connect();
    assert_eq!(
        next.world.float(P, "health"),
        100.0,
        "PutClientInServer ran"
    );
    assert_eq!(next.world.float(P, "stats_restored"), 0.0);
}

// spec H2-16.7: the hub is Hexen II's: Quake's world keeps no clients when it leaves a level,
// and clearing the hub forgets every level
#[test]
fn the_hub_is_hexen2s_and_clears() {
    let mut quake = player(&ledge(), "", "", "");
    let bytes = quake.progs.clone();
    quake.world.server.builtins.engine_mut().changelevel_issued = true;
    quake.world.save_leaving_clients(&progs(&bytes)).unwrap();
    assert_eq!(quake.world.host_state().hub, Hub::default());
    let mut first = level();
    leave_unit(&mut first);
    let mut host = first.world.host_state();
    assert_ne!(host.hub, Hub::default());
    host.set_skill(3.0);
    assert_eq!(host.cvars.value("skill"), Some(3.0));
    host.new_game();
    assert_eq!(host.hub, Hub::default());
    assert_eq!(host.objectives, None);
}

// spec H2-16.4: a header or edict that does not read stops the load: another version, a
// field missing, an edict number outside the array, a block with no brace, a block with no
// number, whose failed read is looked at before its brace
#[test]
fn hexen2_level_state_errors() {
    assert_eq!(SavedLevel::read(b"4\n"), Err(SaveError::Version(4)));
    assert_eq!(SavedLevel::read(b"x"), Err(SaveError::Unreadable));
    assert_eq!(SavedLevel::read(b"5\nc\n1\n"), Err(SaveError::Unreadable));
    let mut run = level();
    let bytes = run.progs.clone();
    let header = "5\nc\n1\ntest\n2\n";
    let styles = "m\n".repeat(64);
    for (edicts, error) in [
        ("9999\n{\n}\n", SaveError::BadNumber(9999)),
        ("-2\n{\n}\n", SaveError::BadNumber(-2)),
        ("3\nx\n}\n", SaveError::NoBrace),
        ("{\n}\n", SaveError::Unreadable),
        ("x\n}\n", SaveError::Unreadable),
    ] {
        let text = format!("{header}{styles}Effects: 0\n{edicts}");
        let state = SavedLevel::read(text.as_bytes()).unwrap();
        let result = run
            .world
            .restore_level(&progs(&bytes), &state, RestoreMode::Loadgame);
        assert_eq!(result, Err(error), "{edicts}");
    }
    let text = format!("{header}m\n");
    let state = SavedLevel::read(text.as_bytes()).unwrap();
    let result = run
        .world
        .restore_level(&progs(&bytes), &state, RestoreMode::Loadgame);
    assert_eq!(result, Err(SaveError::Unreadable));
    assert_eq!(
        SaveError::Unreadable.to_string(),
        "The game could not be loaded properly!"
    );
    assert_eq!(
        SaveError::BadNumber(-2).to_string(),
        "EDICT_NUM: bad number -2"
    );
    assert_eq!(SaveError::Run("ran".to_owned()).to_string(), "ran");
}

// spec H2-16.6: Hexen II's changelevel and changelevel2 take a start spot after the map and
// print their use with no map; restart restore, in any case, restores the kept level
#[test]
fn hexen2_level_commands() {
    let mut run = level();
    let mut host = |text: &str| {
        run.world.console(text);
        let bytes = run.progs.clone();
        run.world.execute_console(&progs(&bytes));
        let printed: Vec<String> = run
            .world
            .take_console_output()
            .iter()
            .map(|line| String::from_utf8_lossy(line).into_owned())
            .collect();
        (run.world.take_host_command(), printed)
    };
    let level = |map: &str, spot: Option<&str>| HostCommand::Changelevel {
        map: map.to_owned(),
        spot: spot.map(str::to_owned),
    };
    let unit = |map: &str, spot: Option<&str>| HostCommand::Changelevel2 {
        map: map.to_owned(),
        spot: spot.map(str::to_owned),
    };
    assert_eq!(host("changelevel demo2\n").0, Some(level("demo2", None)));
    assert_eq!(
        host("changelevel demo2 spot2 x\n").0,
        Some(level("demo2", Some("spot2")))
    );
    assert_eq!(
        host("changelevel2 demo1 1\n").0,
        Some(unit("demo1", Some("1")))
    );
    assert_eq!(host("changelevel2 demo1\n").0, Some(unit("demo1", None)));
    assert_eq!(
        host("changelevel\n"),
        (
            None,
            vec!["changelevel <levelname> : continue game on a new level".to_owned()]
        )
    );
    assert_eq!(
        host("changelevel2\n"),
        (
            None,
            vec!["changelevel2 <levelname> : continue game on a new level in the unit".to_owned()]
        )
    );
    let restart = |from| Some(HostCommand::Restart(from));
    assert_eq!(host("restart RESTORE\n").0, restart(RestartFrom::Saved));
    assert_eq!(host("restart restore x\n").0, restart(RestartFrom::Map));
    assert_eq!(host("restart now\n").0, restart(RestartFrom::Map));
    assert_eq!(host("restart\n").0, restart(RestartFrom::Map));
    assert_eq!(
        level("e1", Some("s")).to_string(),
        "changelevel e1 s",
        "as the console reads it"
    );
    assert_eq!(unit("e1", None).to_string(), "changelevel2 e1");
    assert_eq!(
        HostCommand::Restart(RestartFrom::Saved).to_string(),
        "restart restore"
    );
}

// spec H2-16.4: an edict read is cleared first but the world's, which keeps what the block
// does not name; a modelindex is found again only when the edict has both a modelindex and a
// model
#[test]
fn hexen2_level_state_clears_all_but_the_world() {
    let mut run = level();
    let bytes = run.progs.clone();
    run.world.set_float_field(0, "health", 7.0);
    run.world.set_float_field(FIRST, "armorvalue", 7.0);
    let header = "5\nc\n1\ntest\n2\n";
    let styles = "m\n".repeat(64);
    let edicts = format!(
        "0\n{{\n\"classname\" \"worldspawn\"\n}}\n{FIRST}\n{{\n\"classname\" \"thing\"\n\
         \"model\" \"maps/test.bsp\"\n}}\n"
    );
    let text = format!("{header}{styles}Effects: 0\n{edicts}");
    let state = SavedLevel::read(text.as_bytes()).unwrap();
    run.world
        .restore_level(&progs(&bytes), &state, RestoreMode::Loadgame)
        .unwrap();
    assert_eq!(run.world.float(0, "health"), 7.0);
    assert_eq!(run.world.float(FIRST, "armorvalue"), 0.0);
    assert_eq!(run.world.float(FIRST, "modelindex"), 0.0);
}

// spec H2-16.1: the world's start spot is the one it was spawned with, empty for none
// spec H2-16.2: a carriage return in the level's name is a space in the comment
#[test]
fn hexen2_startspot_and_comment() {
    let mut from = level();
    let next = next_level(SOURCE, "", &mut from);
    assert_eq!(next.world.startspot(), "spot");
    assert_eq!(from.world.startspot(), "");
    let source = SOURCE.replace("\"Hub\"", "\"H\\rub\"");
    let mut run = hexen2_run(&source, &entity("thing", "0 0 64", ""));
    let text = saved(&mut run, GamestateScope::Level(&stamp()));
    assert_eq!(
        text.lines().nth(1),
        Some("H_ub_________________01/02/2026_10:30__")
    );
}

// spec H2-16.8: save writes the level to the hub, drops clients.gip, and gives info.dat (the
// version, the comment, 16 parms, the skill, the map, the time, the player count, five
// settings and the two masks) with every level the hub kept
#[test]
fn hexen2_save_game() {
    let mut run = level();
    run.frames(3, 0.1).unwrap();
    leave_unit(&mut run);
    run.world
        .server
        .builtins
        .engine_mut()
        .objectives
        .set_masks([5, 7]);
    let bytes = run.progs.clone();
    let save = run
        .world
        .save_hexen2_game(&progs(&bytes), &stamp())
        .unwrap();
    assert_eq!(save.files.keys().collect::<Vec<_>>(), ["test.gip"]);
    let info = String::from_utf8(save.info).unwrap();
    let lines: Vec<&str> = info.lines().collect();
    assert_eq!(lines.len(), 29, "{info}");
    assert_eq!(lines[0], "5");
    assert_eq!(lines[1], "Hub__________________01/02/2026_10:30__");
    assert_eq!(lines[2], "0.000000");
    assert_eq!(
        &lines[18..22],
        ["1", "test", &format_f(run.world.time()), "1"]
    );
    assert_eq!(lines[26], "1.000000", "_cl_playerclass");
    assert_eq!(&lines[27..], ["5", "7"]);
    // clients.gip is gone: a restart restore puts the player in anew.
    let mut again = next_level(SOURCE, "", &mut run);
    again
        .world
        .arrive(&progs(&bytes), None, Arrival::Restore)
        .unwrap();
    again.connect();
    assert_eq!(again.world.float(P, "health"), 100.0);
    run.world.set_float_field(P, "health", 0.0);
    assert_eq!(
        run.world.save_hexen2_game(&progs(&bytes), &stamp()),
        Err(SaveError::DeadPlayer)
    );
}

// spec H2-16.8: load empties the hub, reads info.dat into the settings and masks and puts the
// save's levels in the hub; then the level is restored, edict 1's class is the client's, the
// server pauses and the player enters with no spawn function
#[test]
fn hexen2_load_game() {
    let v112 = |source: &str, entities: &str, options: LoadOptions| {
        let progs = compile_hexen2_as(
            SystemDefs::HEXEN2_V112,
            H2_PROGS_V112_CRC,
            &format!("{H2_BUILTINS}{source}"),
        );
        running_from(&hexen2_ledge(), progs, entities, Vec::new(), options)
    };
    let mut run = v112(
        SOURCE,
        &entity("thing", "0 0 64", ""),
        LoadOptions::default(),
    );
    run.connect();
    run.frames(3, 0.1).unwrap();
    run.world.set_float_field(P, "health", 44.0);
    run.world.set_float_field(P, "playerclass", 3.0);
    run.world
        .server
        .builtins
        .engine_mut()
        .objectives
        .set_masks([5, 7]);
    let bytes = run.progs.clone();
    let save = run
        .world
        .save_hexen2_game(&progs(&bytes), &stamp())
        .unwrap();
    let mut host = run.world.host_state();
    host.objectives = Some([1, 1]);
    let map = host
        .load_hexen2_game(&save, ObjectiveMasks::Required)
        .unwrap();
    assert_eq!(map, "test");
    assert_eq!(host.objectives, Some([5, 7]));
    assert_eq!(host.cvars.text("skill"), Some("1"));
    assert_eq!(host.cvars.value("deathmatch"), Some(0.0));
    let state = SavedLevel::read(host.saved_level("test").unwrap()).unwrap();
    let options = LoadOptions {
        host: Some(host),
        ..LoadOptions::default()
    };
    let mut next = v112(SOURCE, "", options);
    next.world
        .arrive(&progs(&bytes), Some(&state), Arrival::Load)
        .unwrap();
    assert!(next.world.server.paused);
    assert_eq!(next.world.setting_text("_cl_playerclass"), Some("3.000000"));
    assert_eq!(float_global(&next, "cl_playerclass"), 3.0);
    assert_eq!(
        next.world.server.builtins.engine().objectives.masks(),
        [5, 7]
    );
    next.connect();
    assert_eq!(next.world.float(P, "health"), 44.0, "no PutClientInServer");
    assert_eq!(
        next.world.arrive(&progs(&bytes), None, Arrival::Load),
        Err(SaveError::Unreadable)
    );
}

// spec H2-8.8: the masks must read whenever the search path holds the mission pack
#[test]
fn hexen2_masks_follow_the_mission_pack() {
    assert_eq!(
        ObjectiveMasks::from(MissionPack::Present),
        ObjectiveMasks::Required
    );
    assert_eq!(
        ObjectiveMasks::from(MissionPack::Absent),
        ObjectiveMasks::Optional
    );
}

// spec H2-16.8: info.dat's fields must read, the masks only for the mission pack; a setting
// below 0 is left at 0, a mask that does not read keeps the one before, and a float skill is
// rounded as (int)(tempf + 0.1)
#[test]
fn hexen2_load_game_info() {
    let parms = "0\n".repeat(16);
    let info = |tail: &str| Hexen2Save {
        info: format!("5\nc\n{parms}1.95\ndemo1\n3\n1\n-1\n1\n2\n0\n4\n{tail}").into_bytes(),
        files: [
            ("demo1.gip".to_owned(), b"5\n".to_vec()),
            ("x.txt".to_owned(), Vec::new()),
        ]
        .into_iter()
        .collect(),
    };
    let mut host = level().world.host_state();
    host.objectives = Some([8, 9]);
    assert_eq!(
        host.clone()
            .load_hexen2_game(&info("1\n"), ObjectiveMasks::Required),
        Err(SaveError::Unreadable)
    );
    let map = host
        .load_hexen2_game(&info("1\n"), ObjectiveMasks::Optional)
        .unwrap();
    assert_eq!(map, "demo1");
    assert_eq!(host.cvars.text("skill"), Some("2"));
    assert_eq!(host.cvars.value("deathmatch"), Some(0.0));
    assert_eq!(host.cvars.value("coop"), Some(1.0));
    assert_eq!(host.cvars.value("teamplay"), Some(2.0));
    assert_eq!(host.cvars.value("_cl_playerclass"), Some(4.0));
    assert_eq!(host.objectives, Some([1, 9]));
    assert_eq!(host.saved_level("demo1"), Some(&b"5\n"[..]));
    assert_eq!(host.saved_level("x.txt"), None);
    for bad in ["4\n", "5\nc\n", &format!("5\nc\n{parms}1\ndemo1\n3\n1\n")] {
        let save = Hexen2Save {
            info: bad.as_bytes().to_vec(),
            files: BTreeMap::new(),
        };
        let expected = if bad == "4\n" {
            SaveError::Version(4)
        } else {
            SaveError::Unreadable
        };
        assert_eq!(
            host.load_hexen2_game(&save, ObjectiveMasks::Optional),
            Err(expected),
            "{bad}"
        );
    }
}

// spec H2-16.8: a level change keeps the objectives; a new game sets them as Host_Map_f does
#[test]
fn hexen2_objectives_carry_over_a_level_change() {
    let mut first = level();
    first
        .world
        .server
        .builtins
        .engine_mut()
        .objectives
        .set_masks([3, 4]);
    let next = next_level(SOURCE, "", &mut first);
    assert_eq!(
        next.world.server.builtins.engine().objectives.masks(),
        [3, 4]
    );
    let mut host = first.world.host_state();
    host.new_game();
    let options = LoadOptions {
        host: Some(host),
        ..LoadOptions::default()
    };
    let fresh = hexen2_with(&hexen2_ledge(), SOURCE, "", Vec::new(), options);
    assert_eq!(
        fresh.world.server.builtins.engine().objectives.masks(),
        [0, 0]
    );
}

// spec H2-16.8: Hexen II refuses a save name that starts with a dot or has two, and prints
// save's use with no single name
#[test]
fn hexen2_save_names() {
    let mut run = level();
    for (name, said) in [
        (".x", "Invalid save name."),
        ("a..b", "Invalid save name."),
        ("a b", "save <savename> : save a game"),
    ] {
        run.world.console(&format!("save {name}\n"));
        let bytes = run.progs.clone();
        run.world.execute_console(&progs(&bytes));
        let printed: Vec<String> = run
            .world
            .take_console_output()
            .iter()
            .map(|line| String::from_utf8_lossy(line).into_owned())
            .collect();
        assert_eq!(printed, [said]);
        assert_eq!(run.world.take_host_command(), None);
    }
    run.world.console("save s1\n");
    let bytes = run.progs.clone();
    run.world.execute_console(&progs(&bytes));
    assert_eq!(
        run.world.take_host_command(),
        Some(HostCommand::Save("s1".to_owned()))
    );
}

// spec H2-16.7: a client entering reads its own edict alone from the clients the level was
// arrived with
#[test]
fn hexen2_each_client_restores_its_own_edict() {
    let two = LoadOptions {
        maxplayers: crate::MaxPlayers::new(2),
        ..LoadOptions::default()
    };
    let things = entity("thing", "0 0 64", "");
    let mut first = hexen2_with(&hexen2_ledge(), SOURCE, &things, Vec::new(), two);
    first.connect();
    first.connect();
    first.world.set_float_field(P, "health", 33.0);
    first.world.set_float_field(P + 1, "health", 22.0);
    leave_unit(&mut first);
    let mut next = next_level(SOURCE, &things, &mut first);
    let bytes = next.progs.clone();
    next.world
        .arrive(&progs(&bytes), None, Arrival::Unit)
        .unwrap();
    next.connect();
    assert_eq!(next.world.float(P, "health"), 33.0);
    assert_eq!(next.world.float(P + 1, "health"), 0.0);
}

// spec H2-13.18: `playerclass` typed at the console sets `_cl_playerclass` and, the server
// active, the progs' `cl_playerclass`; with no argument it names the class, and it refuses one
// out of range as a client's command does
#[test]
fn hexen2_console_sets_the_player_class() {
    let progs_bytes = compile_hexen2_as(
        SystemDefs::HEXEN2_V112,
        H2_PROGS_V112_CRC,
        &format!("{H2_BUILTINS}{SOURCE}"),
    );
    let mut run = running_from(
        &hexen2_ledge(),
        progs_bytes,
        "",
        Vec::new(),
        LoadOptions::default(),
    );
    let mut typed = |text: &str| {
        run.world.console(text);
        let bytes = run.progs.clone();
        run.world.execute_console(&progs(&bytes));
        run.world
            .take_console_output()
            .iter()
            .map(|line| String::from_utf8_lossy(line).into_owned())
            .collect::<Vec<_>>()
            .concat()
    };
    assert_eq!(typed("playerclass 3\n"), "");
    assert_eq!(
        typed("playerclass\n"),
        "\"playerclass\" is 3 (\"Necromancer\")"
    );
    assert_eq!(typed("playerclass 9\n"), "Invalid player class.");
    assert_eq!(run.world.setting_text("_cl_playerclass"), Some("3.000000"));
    assert_eq!(float_global(&run, "cl_playerclass"), 3.0);
}

// spec FTEBI-21.58: a player whom a level change has restored is told where to look as well
#[test]
fn a_restored_player_is_told_where_to_look() {
    let options = LoadOptions {
        profile: GameProfile::new(Game::Hexen2, Engine::Fteqw).unwrap(),
        ..LoadOptions::default()
    };
    let things = entity("thing", "0 0 64", "");
    let mut run = hexen2_with(&hexen2_ledge(), SOURCE, &things, Vec::new(), options);
    let bytes = run.progs.clone();
    run.world.with_call(&progs(&bytes), |call| {
        call.set_float(P, "stats_restored", 1.0);
        call.set_angles(P, "v_angle", [0.0, 90.0, 0.0]);
    });
    run.connect();
    assert_eq!(run.world.float(P, "stats_restored"), 1.0);
    let sent = run.world.take_messages(ClientId::FIRST).packets.concat();
    // `svc_setangle`, and a quarter of a turn in bytes.
    assert!(sent.windows(4).any(|bytes| bytes == [10, 0, 64, 0]));
}

// spec FTEBI-30.12: a level of a hub that FTE runs has its late names and styles again
#[test]
fn a_level_of_ftes_keeps_late_names() {
    let options = LoadOptions {
        profile: GameProfile::new(Game::Hexen2, Engine::Fteqw).unwrap(),
        ..LoadOptions::default()
    };
    let things = entity("thing", "0 0 64", "");
    let start = || {
        hexen2_with(
            &hexen2_ledge(),
            SOURCE,
            &things,
            Vec::new(),
            options.clone(),
        )
    };
    let mut first = start();
    first.connect();
    let bytes = first.progs.clone();
    let progs = progs(&bytes);
    let sounds = first
        .world
        .server
        .builtins
        .engine()
        .precache_names(Precache::Sound)
        .len()
        .max(1);
    let late = [
        format!("sv.sound_precache {sounds} \"late.wav\"\n"),
        "sv.particle_precache 1 \"late.smoke\"\n".to_owned(),
        "sv.lightstyles 3 \"ab\" 1 0.5 0\n".to_owned(),
        "sv.lightstyles 300 \"cd\" 1 1 1\n".to_owned(),
    ];
    first
        .world
        .call(&progs)
        .restore_lines(late.concat().as_bytes());
    let text = saved(&mut first, GamestateScope::Level(&stamp()));
    let state = SavedLevel::read(text.as_bytes()).unwrap();
    let mut again = start();
    again
        .world
        .restore_level(&progs, &state, RestoreMode::Loadgame)
        .unwrap();
    let lines = String::from_utf8(again.world.server.saved_lines()).unwrap();
    for line in late {
        assert!(lines.contains(&line), "{line}");
    }
    let clients = saved(&mut first, GamestateScope::Clients);
    assert!(!clients.contains("sv."), "they have none of it");
}

// spec FTEVM-24.13: a level of a hub keeps the globals of each added program, and an entity the
// fields and the functions that one gave it; a program that the level's start did not add is added
// spec FTEVM-24.11: the game itself is not saved
#[test]
fn a_level_of_a_hub_keeps_added_programs() {
    const ADDED: &str = "float total; string named; .float extra;\n\
        void() count = { total = total + 1; self.extra = self.extra + 10; \
        self.frags = self.extra; self.nextthink = time + 0.1; };\n\
        void() take = { total = 40; named = \"a \\\"b\\\"\\n}\\n\"; self.extra = 5; \
        self.think = count; };\n";
    const ADDS: &str = "float(string name) addprogs = #0;\n\
        __variant(float program, string name, ...) externcall = #0;\n\
        .float extra; float apart;\n\
        void() thing = { self.nextthink = time + 0.1; if (cvar(\"t_adds\")) { apart = 9; \
        externcall(addprogs(\"more.dat\"), \"take\"); } };\n";
    const THING: usize = FIRST;
    let added = compile_hexen2(ADDED);
    let things = entity("thing", "0 0 64", "");
    let start = |adds: &str| {
        let options = LoadOptions {
            profile: GameProfile::new(Game::Hexen2, Engine::Fteqw).unwrap(),
            settings: vec![("t_adds".to_owned(), adds.to_owned())],
            ..LoadOptions::default()
        };
        let files = vec![("more.dat".to_owned(), added.clone())];
        hexen2_with(&hexen2_ledge(), ADDS, &things, files, options)
    };
    let mut first = start("1");
    first.connect();
    first.world.set_float_field(P, "health", 100.0);
    first.frames(3, 0.1).unwrap();
    let bytes = first.progs.clone();
    let progs = progs(&bytes);
    let held = |run: &Running, name: &[u8]| {
        let machine = &run.world.machine;
        let within = InProgram::First;
        let def = machine.find_global(&progs, name, within).unwrap();
        machine.global(i32::try_from(def.ofs).unwrap()).unwrap()
    };
    let total = held(&first, b"total").as_f32();
    let extra = first.world.float(THING, "frags");
    assert!(total > 40.0 && extra > 5.0, "{total} {extra}");

    let text = saved(&mut first, GamestateScope::Level(&stamp()));
    let state = SavedLevel::read(text.as_bytes()).unwrap();
    for adds in ["0", "1"] {
        let mut again = start(adds);
        again
            .world
            .restore_level(&progs, &state, RestoreMode::Loadgame)
            .unwrap();
        assert_eq!(held(&again, b"total").as_f32(), total, "{adds}");
        assert_eq!(held(&again, b"apart").as_f32(), 9.0, "{adds}");
        let named = RawState::string(&again.world, &progs, held(&again, b"named"));
        assert_eq!(named, b"a \"b\"\n}\n", "{adds}");
        assert_eq!(again.world.float(THING, "frags"), extra, "{adds}");
        again.frames(3, 0.1).unwrap();
        assert!(held(&again, b"total").as_f32() > total, "{adds}");
        assert!(again.world.float(THING, "frags") > extra, "{adds}");
    }
    assert_eq!(first.world.save_game(&progs).err(), Some(SaveError::Added));
}
