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

use qc_codegen::compile_module;
use qc_edict::system::SystemDefs;
use qc_progs::{Def, Game, Progs, ReadError, ReadOptions};
use qc_sema::{Db, FileId, ModuleInput};
use qc_types::Etype;

/// The progs our compiler writes for `game`'s system definitions, each entry point an empty
/// function.
fn defs_progs(game: Game) -> Vec<u8> {
    let defs = SystemDefs::of(game);
    let mut bodies = String::new();
    for var in defs.globals() {
        if var.etype == Etype::Function {
            _ = writeln!(bodies, "void() {} = {{}};", var.name);
        }
    }
    let files = [("defs.qc", defs.defs_source()), ("bodies.qc", bodies)];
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
