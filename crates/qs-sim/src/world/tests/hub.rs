// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's level states (H2-16): a level written as `SaveGamestate` writes it and read
//! back into a newly spawned one, and the clients brought from the level left.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::string_slice,
    reason = "test code: a failed unwrap or index is a failed test; the text sliced is ASCII"
)]

use qc_progs::{Progs, ReadOptions};
use qc_types::{PROGS_OFS_PARM0, Slot};

use super::hexen2::{FIRST, hexen2_ledge, hexen2_run, hexen2_with};
use super::{P, Running, entity};
use crate::LoadOptions;
use crate::world::SaveError;
use crate::world::hub::{GamestateScope, LevelState, RestoreMode, SaveStamp};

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
fn saved(run: &mut Running, scope: GamestateScope) -> String {
    let bytes = run.progs.clone();
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let text = run.world.save_gamestate(&progs, scope, &stamp()).unwrap();
    String::from_utf8(text).unwrap()
}

// spec H2-16.2: the version, the comment, skill, map and time, 64 light styles, the effects,
// -1 and the globals, then each edict from 1
#[test]
fn hexen2_level_state_layout() {
    let mut run = level();
    let text = saved(&mut run, GamestateScope::Level);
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
    let text = saved(&mut run, GamestateScope::Level);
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
    let text = saved(&mut run, GamestateScope::Level);
    assert!(!text.contains(&format!("\n{FIRST}\n{{")), "{text}");
    assert!(text.contains(&format!("\n{MARKS}\n{{")), "{text}");
    let clients = saved(&mut run, GamestateScope::Clients);
    assert!(clients.starts_with("5\n1\n{\n"), "{clients}");
    assert_eq!(clients.matches('{').count(), 1);
    run.world.set_float_field(P, "flags", 1_048_576.0);
    assert_eq!(saved(&mut run, GamestateScope::Clients), "5\n");
}

/// A new level of the same map at `startspot`, carrying `carried` serverflags 4, before
/// anyone has entered.
fn next_level(source: &str, entities: &str, from: &mut Running) -> Running {
    let bytes = from.progs.clone();
    let progs = progs(&bytes);
    from.world.set_global("serverflags", Slot::from_f32(4.0));
    let carried = from.world.save_spawn_parms(&progs).unwrap();
    let options = LoadOptions {
        startspot: Some("spot".to_owned()),
        carried: Some(carried),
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
    let text = saved(&mut first, GamestateScope::Level);
    let mut next = next_level(SOURCE, &entities, &mut first);
    assert_eq!(string_global(&next, "startspot"), b"spot");
    next.world.set_global("serverflags", Slot::from_f32(9.0));
    let bytes = next.progs.clone();
    let state = LevelState::read(text.as_bytes()).unwrap();
    assert_eq!((state.skill, state.map.as_str()), (1.0, "test"));
    next.world
        .restore_level(&progs(&bytes), &state, RestoreMode::Changelevel)
        .unwrap();
    assert_eq!(next.world.float(FIRST, "health"), health);
    assert_eq!(next.world.time(), f64::from(state.time));
    assert!(next.world.builtins.paused);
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
    let text = saved(&mut first, GamestateScope::Level);
    let entities = [entity("thing", "0 0 64", ""), entity("thing", "0 0 64", "")].concat();
    let mut next = next_level(SOURCE, &entities, &mut first);
    let state = LevelState::read(text.as_bytes()).unwrap();
    let before = next.world.num_edicts();
    let bytes = next.progs.clone();
    next.world
        .restore_level(&progs(&bytes), &state, RestoreMode::Loadgame)
        .unwrap();
    assert_eq!(next.world.time(), f64::from(state.time));
    assert!(!next.world.builtins.paused);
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
    assert!(!restart.world.builtins.paused);
}

// spec H2-16.5: RestoreClients reads the clients back marked stats_restored, then runs
// ClientReEnter for each active client with its parms and PARM0 the time since, and writes
// the clients again
#[test]
fn hexen2_restore_clients() {
    let mut first = level();
    first.world.set_float_field(P, "health", 33.0);
    let clients = saved(&mut first, GamestateScope::Clients);
    let mut next = level();
    let bytes = next.progs.clone();
    let written = next
        .world
        .restore_clients(&progs(&bytes), clients.as_bytes(), 2.5, &stamp())
        .unwrap();
    assert_eq!(next.world.float(P, "health"), 33.0);
    assert_eq!(next.world.float(P, "stats_restored"), 1.0);
    assert_eq!(next.world.float(P, "armorvalue"), 1.0);
    assert_eq!(next.world.float(P, "team"), 1.0);
    let parm0 = next
        .world
        .machine
        .global(i32::from(PROGS_OFS_PARM0))
        .unwrap();
    assert_eq!(parm0.as_f32(), 2.5);
    let written = String::from_utf8(written).unwrap();
    assert!(
        written.contains("\"stats_restored\" \"1.000000\""),
        "{written}"
    );
    assert!(written.contains("\"armorvalue\" \"1.000000\""), "{written}");
}

// spec H2-16.4: a header or edict that does not read stops the load: another version, a
// field missing, an edict number outside the array, a block with no brace, a block with no
// number
#[test]
fn hexen2_level_state_errors() {
    assert_eq!(LevelState::read(b"4\n"), Err(SaveError::Version(4)));
    assert_eq!(LevelState::read(b"x"), Err(SaveError::Unreadable));
    assert_eq!(LevelState::read(b"5\nc\n1\n"), Err(SaveError::Unreadable));
    let mut run = level();
    let bytes = run.progs.clone();
    let header = "5\nc\n1\ntest\n2\n";
    let styles = "m\n".repeat(64);
    for (edicts, error) in [
        ("9999\n{\n}\n", SaveError::BadNumber(9999)),
        ("-2\n{\n}\n", SaveError::BadNumber(-2)),
        ("3\nx\n}\n", SaveError::NoBrace),
        ("{\n}\n", SaveError::Unreadable),
    ] {
        let text = format!("{header}{styles}Effects: 0\n{edicts}");
        let state = LevelState::read(text.as_bytes()).unwrap();
        let result = run
            .world
            .restore_level(&progs(&bytes), &state, RestoreMode::Loadgame);
        assert_eq!(result, Err(error), "{edicts}");
    }
    let text = format!("{header}m\n");
    let state = LevelState::read(text.as_bytes()).unwrap();
    let result = run
        .world
        .restore_level(&progs(&bytes), &state, RestoreMode::Loadgame);
    assert_eq!(result, Err(SaveError::Unreadable));
    assert_eq!(
        run.world
            .restore_clients(&progs(&bytes), b"6\n", 0.0, &stamp()),
        Err(SaveError::Version(6))
    );
}
