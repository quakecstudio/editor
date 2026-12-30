// SPDX-License-Identifier: GPL-3.0-or-later

//! The numbers FTEQW gives its builtins (FTEBI-1), its limits (FTEBI-2) and what its stores keep.

use qc_progs::Game;

use super::buffers::{Buffers, Kept, number_of};
use super::hash::{Tables, Value, ValueType};
use super::{Function, Numbers, ProgramKind};
use crate::engine_state::{EngineProfile, MessageDest, Precache};

// spec FTEBI-1.1: the numbers each program has; a number past them is no builtin
// spec FTEBI-1.2: a game's own numbers, and an extension number that two builtins ask for
// spec FTEBI-1.3: the client's and the menu's numbers
#[test]
fn a_games_numbers_are_its_own() {
    let quake = Numbers::new(ProgramKind::Server(Game::Quake));
    let quakeworld = Numbers::new(ProgramKind::Server(Game::QuakeWorld));
    // `log` and `precache_vwep_model` both ask for 532.
    assert_eq!(quake.function(532), None);
    assert_eq!(quakeworld.function(532), Some(Function::PrecacheVwepModel));
    for numbers in [&quake, &quakeworld] {
        // QuakeWorld's own number, and an extension of Quake's.
        assert_eq!(numbers.function(82), Some(Function::Multicast));
        assert_eq!(numbers.function(1), Some(Function::Makevectors));
        assert_eq!(numbers.function(0), None);
        assert_eq!(numbers.function(1024), None);
    }
    let client = Numbers::new(ProgramKind::Client);
    assert_eq!(client.function(3), Some(Function::CsSetModel));
    assert_eq!(client.function(800), None);
    let menu = Numbers::new(ProgramKind::Menu);
    assert_eq!(menu.function(8), Some(Function::Normalize));
}

// spec FTEBI-1.4: a builtin with no number gets the highest one that is free, and the next one
// the number below; a name the engine lacks gets none
#[test]
fn a_named_builtin_gets_the_highest_free_number() {
    for (kind, last) in [
        (ProgramKind::Server(Game::Quake), 1023),
        (ProgramKind::Client, 799),
        (ProgramKind::Menu, 1023),
    ] {
        let mut numbers = Numbers::new(kind);
        assert_eq!(numbers.function(last), None);
        assert_eq!(numbers.map_named(b"json_parse"), Some(last), "{kind:?}");
        assert!(numbers.function(last).is_some());
        assert_eq!(numbers.map_named(b"crossproduct"), last.checked_sub(1));
        assert_eq!(numbers.map_named(b"no_such_builtin"), None);
        assert_eq!(numbers.map_named(b"fixme"), None);
    }
    let mut full = Numbers::new(ProgramKind::Client);
    while full.map_named(b"json_parse").is_some() {}
    assert_eq!(
        full.functions.iter().skip(1).position(Option::is_none),
        None
    );
}

// spec FTEBI-1.1: every game's server has the same numbers
// spec FTEBI-2.2: the models and sounds a server has room for
// spec FTEBI-2.3: the size of each message, and of an angle and a coordinate
#[test]
fn the_limits_are_ftes() {
    let fte = EngineProfile::Fteqw;
    for game in [Game::Quake, Game::QuakeWorld, Game::Hexen2] {
        assert_eq!(fte.builtin_limit(game), Some(1024));
    }
    assert_eq!(fte.precache_limit(Precache::Model), 16384);
    assert_eq!(fte.precache_limit(Precache::Sound), 4096);
    assert_eq!(fte.message_limit(MessageDest::Broadcast), Some(1024));
    for dest in [MessageDest::All, MessageDest::Init, MessageDest::Multicast] {
        assert_eq!(fte.message_limit(dest), Some(65536));
    }
    assert_eq!((fte.angle_bytes(), fte.coord_bytes()), (2, 4));
}

// spec FTEBI-6.1: a handle below the first is no buffer's
#[test]
fn a_number_below_the_first_is_none() {
    assert_eq!(number_of(3.0, 1.0), Some(2));
    assert_eq!(number_of(0.5, 1.0), Some(0));
    assert_eq!(number_of(0.0, 1.0), None);
    assert_eq!(number_of(-7.0, 0.0), None);
}

// spec FTEBI-6.1: a saved game has the buffers that were not made for now
#[test]
fn a_buffer_for_now_is_not_saved() {
    let mut buffers = Buffers::default();
    let first = buffers.create(Kept::ForNow);
    buffers.create(Kept::InSaves);
    assert_eq!(first.to_bits(), 1.0_f32.to_bits());
    let saved: Vec<_> = buffers.saved().map(|(handle, _)| handle).collect();
    assert_eq!(saved, [2]);
}

// spec FTEBI-7.6: table 0 cannot be destroyed
#[test]
fn the_lasting_table_stays() {
    let mut tables = Tables::default();
    let text = Value::Text(b"text".to_vec());
    if let Some(table) = tables.get_mut(0.0) {
        table.add(b"name".to_vec(), ValueType::STRING, text.clone());
    }
    tables.destroy(0.0);
    let table = tables.get_mut(0.0);
    assert_eq!(
        table.and_then(|table| table.get(b"name", None, 0).cloned()),
        Some(text)
    );
}
