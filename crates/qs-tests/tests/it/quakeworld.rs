// SPDX-License-Identifier: GPL-3.0-or-later

//! QuakeWorld's system definitions compiled by our compiler give the header CRC QuakeWorld's
//! engine requires, and the program loads under that game only (L-93, QW-1).

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::fmt::Write as _;
use std::path::PathBuf;

use qc_builtins::MockBuiltins;
use qc_codegen::compile_module;
use qc_edict::system::SystemDefs;
use qc_progs::{Def, Game, Progs, ReadError, ReadOptions};
use qc_sema::{Db, FileId, ModuleInput};
use qc_types::{Etype, Slot};
use qc_vm::{Machine, NoObserver, ServerState};

/// The progs our compiler writes for `game`'s system definitions, each entry point an empty
/// function.
fn defs_progs(game: Game) -> Vec<u8> {
    progs_with(game, "")
}

/// The progs our compiler writes for `game`'s system definitions and `source`, each entry point
/// an empty function.
fn progs_with(game: Game, source: &str) -> Vec<u8> {
    let defs = SystemDefs::of(game);
    let mut bodies = String::new();
    for var in defs.globals() {
        if var.etype == Etype::Function {
            _ = writeln!(bodies, "void() {} = {{}};", var.name);
        }
    }
    let files = [
        ("defs.qc", defs.defs_source()),
        ("bodies.qc", bodies),
        ("source.qc", source.to_owned()),
    ];
    let names = files.each_ref().map(|(name, _)| (*name).to_owned());
    let mut db = Db::new();
    let mut input = ModuleInput::default();
    for (i, (name, text)) in files.into_iter().enumerate() {
        db.set_file(FileId::new(i), PathBuf::from(name), text.into_bytes());
        input.compiled.push(FileId::new(i));
    }
    let compiled = compile_module(&mut db, &input, |id| names[id.index()].clone()).unwrap();
    qc_progs::write(&compiled.progs).unwrap()
}

// spec QW-1.2: QuakeWorld's system definitions compiled carry header CRC 54730, which
// QuakeWorld's engine loads and Quake's refuses; Quake's carry 5927 and the reverse holds
#[test]
fn each_games_definitions_compile_to_its_header_crc() {
    for (game, other) in [
        (Game::Quake, Game::QuakeWorld),
        (Game::QuakeWorld, Game::Quake),
    ] {
        let bytes = defs_progs(game);
        let progs = Progs::read_with(&bytes, ReadOptions::of(game)).unwrap();
        assert_eq!(progs.header().crc, game.header_crc(), "{game:?}");
        assert_eq!(
            Progs::read_with(&bytes, ReadOptions::of(other)).map(drop),
            Err(ReadError::HeaderCrc {
                crc: game.header_crc()
            }),
            "{game:?}"
        );
    }
}

// spec QW-1.3, QW-1.4: a program compiled against QuakeWorld's definitions puts each system
// global and field at the slot QuakeWorld's table gives
#[test]
fn quake_world_definitions_compile_to_their_slots() {
    let bytes = defs_progs(Game::QuakeWorld);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let defs = SystemDefs::QUAKE_WORLD;
    let name = |def: Def| String::from_utf8_lossy(progs.string(def.s_name).unwrap()).into_owned();
    for (table, defs_of_progs) in [
        (
            defs.globals(),
            progs.global_defs().iter().collect::<Vec<_>>(),
        ),
        (defs.fields(), progs.field_defs().iter().collect()),
    ] {
        for var in table {
            let def = defs_of_progs
                .iter()
                .find(|def| name(**def) == var.name)
                .unwrap();
            assert_eq!(usize::try_from(def.ofs).unwrap(), var.slot, "{}", var.name);
        }
    }
    assert_eq!(progs.header().entityfields, 102);
}

// spec QW-1.5: STATE and a builtin write each system field at the slot QuakeWorld's
// definitions give it: frame, think and nextthink from STATE, mins, maxs and size from setsize
#[test]
fn state_and_builtins_write_quake_world_slots() {
    let source = "void(entity e, vector min, vector max) setsize = #4;\n\
                  void() run = [7, run] { setsize(self, '1 2 3', '4 6 8'); };\n";
    let bytes = progs_with(Game::QuakeWorld, source);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut machine = Machine::new(&progs, 0).unwrap();
    let edict = machine.edicts_mut().alloc(1.0).unwrap().number();
    let value = machine
        .edicts()
        .edict_num(i32::try_from(edict.index()).unwrap())
        .unwrap();
    let qw = SystemDefs::QUAKE_WORLD;
    let global = |name| i32::try_from(qw.global_by_name(name).unwrap().slot).unwrap();
    machine
        .set_global(global("self"), Slot::from_i32(value.bits()))
        .unwrap();
    machine
        .set_global(global("time"), Slot::from_f32(2.0))
        .unwrap();
    let run = progs
        .functions()
        .iter()
        .position(|f| progs.string(f.s_name).unwrap() == b"run")
        .unwrap();
    let mut builtins = MockBuiltins::default();
    machine
        .execute_program(
            &progs,
            ServerState::Active,
            &mut builtins,
            &mut NoObserver,
            i32::try_from(run).unwrap(),
        )
        .unwrap();
    let field = |name: &str, offset: usize| {
        let slot = qw.field_by_name(name).unwrap().slot + offset;
        machine.edicts().field(edict, slot).unwrap()
    };
    assert_eq!(field("frame", 0).as_f32(), 7.0);
    assert_eq!(field("think", 0).as_i32(), i32::try_from(run).unwrap());
    assert_eq!(field("nextthink", 0).as_f32(), 2.1);
    let vector = |name: &str| [0, 1, 2].map(|i| field(name, i).as_f32());
    assert_eq!(vector("mins"), [1.0, 2.0, 3.0]);
    assert_eq!(vector("maxs"), [4.0, 6.0, 8.0]);
    assert_eq!(vector("size"), [3.0, 4.0, 5.0]);
}
