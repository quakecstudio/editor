// SPDX-License-Identifier: GPL-3.0-or-later

//! The numbers FTEQW gives its builtins (FTEBI-1), its limits (FTEBI-2) and what its stores keep.

use qc_progs::Game;

use super::buffers::{Buffers, Kept, number_of};
use super::extensions::{Extension, Logic, Mvdsv, Offered, Rules};
use super::hash::{Tables, Value, ValueType};
use super::settings::OTHER_NAMES;
use super::{Function, Numbers, ProgramKind};
use crate::engine_state::{EngineProfile, EngineState, MessageDest, Precache};

// spec FTEBI-1.1: the numbers each program has; a number past them is no builtin
// spec FTEBI-1.2: a game's own numbers, and an extension number that two builtins ask for
// spec FTEBI-1.3: the client's and the menu's numbers
#[test]
fn a_games_numbers_are_its_own() {
    let quake = Numbers::new(ProgramKind::Server(Game::Quake), Rules::default());
    let quakeworld = Numbers::new(ProgramKind::Server(Game::QuakeWorld), Rules::default());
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
    let client = Numbers::new(ProgramKind::Client, Rules::default());
    assert_eq!(client.function(3), Some(Function::CsSetModel));
    assert_eq!(client.function(800), None);
    let menu = Numbers::new(ProgramKind::Menu, Rules::default());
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
        let mut numbers = Numbers::new(kind, Rules::default());
        assert_eq!(numbers.function(last), None);
        assert_eq!(numbers.map_named(b"json_parse"), Some(last), "{kind:?}");
        assert!(numbers.function(last).is_some());
        assert_eq!(numbers.map_named(b"crossproduct"), last.checked_sub(1));
        assert_eq!(numbers.map_named(b"no_such_builtin"), None);
        assert_eq!(numbers.map_named(b"fixme"), None);
    }
    let mut full = Numbers::new(ProgramKind::Client, Rules::default());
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

// spec FTEBI-2.7: a setting of the game's own starts at FTE's value, unless something has set it
// spec FTEBI-2.9: Quake's and Hexen II's own values
#[test]
fn a_game_has_settings_of_its_own() {
    let started = |game: Game| {
        let mut engine = EngineState::new("test", 0, 1);
        engine.cvars.create("sv_friction", "6");
        engine.cvars.set("sv_friction", "7");
        engine.start_fteqw(ProgramKind::Server(game), game, Logic::Original);
        engine
    };
    let text = |engine: &EngineState, name: &str| engine.cvars.text(name).map(str::to_owned);
    for (game, coordinates, speed, landing) in [
        (Game::Quake, "", "320", "demon/dland2.wav"),
        (Game::QuakeWorld, "", "320", "demon/dland2.wav"),
        (Game::Hexen2, "1", "640", "fx/thngland.wav"),
    ] {
        let engine = started(game);
        assert_eq!(text(&engine, "sv_bigcoords").as_deref(), Some(coordinates));
        assert_eq!(text(&engine, "sv_maxspeed").as_deref(), Some(speed));
        assert_eq!(text(&engine, "sv_sound_land").as_deref(), Some(landing));
        assert_eq!(text(&engine, "sv_friction").as_deref(), Some("7"));
    }
}

// spec FTEBI-2.8: the two names of a setting are one setting
#[test]
fn a_setting_has_two_names() {
    let mut engine = EngineState::new("test", 0, 1);
    engine.start_fteqw(
        ProgramKind::Server(Game::Quake),
        Game::Quake,
        Logic::Original,
    );
    for (other, name) in OTHER_NAMES {
        engine.cvars.set(other, "3");
        assert_eq!(engine.cvars.text(name), Some("3"), "{other}");
        engine.cvars.set(name, "4");
        assert_eq!(engine.cvars.text(other), Some("4"), "{name}");
    }
}

// spec FTEBI-1.6: MVDSV's builtins at MVDSV's numbers, for a QuakeWorld program alone
#[test]
fn mvdsv_is_imitated() {
    let rules = Rules {
        mvdsv: Mvdsv::Imitated,
        ..Rules::default()
    };
    let numbers = |game| Numbers::new(ProgramKind::Server(game), rules);
    let quakeworld = numbers(Game::QuakeWorld);
    assert_eq!(quakeworld.function(83), Some(Function::ExecuteCommand));
    assert_eq!(quakeworld.function(96), Some(Function::Readcmd));
    assert_eq!(quakeworld.function(103), Some(Function::Forcedemoframe));
    let quake = numbers(Game::Quake);
    assert_eq!(quake.function(96), Some(Function::Bound));
    assert_eq!(quake.function(99), Some(Function::Checkextension));
}

// spec FTEBI-1.6: the extensions' numbers only when they are asked for
// spec FTEBI-1.6: the re-release's builtins, and no extension's
#[test]
fn some_programs_start_without_the_extensions() {
    let quake = ProgramKind::Server(Game::Quake);
    let asked = Numbers::new(
        quake,
        Rules {
            offered: Offered::Asked,
            ..Rules::default()
        },
    );
    let rerelease = Numbers::new(
        quake,
        Rules {
            logic: Logic::Rerelease,
            ..Rules::default()
        },
    );
    for numbers in [&asked, &rerelease] {
        assert_eq!(numbers.function(1), Some(Function::Makevectors));
        // `multicast`.
        assert_eq!(numbers.function(82), None);
        assert_eq!(numbers.function(218), None);
    }
    assert_eq!(asked.function(90), None);
    assert_eq!(rerelease.function(90), Some(Function::CenterprintQex));
    assert_eq!(rerelease.function(99), Some(Function::Checkextension));
}

// spec FTEBI-1.6: the settings that change the numbers, and what is printed
#[test]
fn the_settings_change_the_numbers() {
    let started = |name: &str| {
        let mut engine = EngineState::new("test", 0, 1);
        engine.cvars.create(name, "0");
        engine.cvars.set(name, "1");
        let game = Game::QuakeWorld;
        engine.start_fteqw(ProgramKind::Server(game), game, Logic::Original);
        engine.fte
    };
    let imitating = started("pr_imitatemvdsv");
    assert_eq!(imitating.numbers.function(88), Some(Function::Substr));
    assert!(imitating.console.starts_with(b"Be aware that MVDSV"));
    let tested = started("pr_compatabilitytest");
    assert_eq!(tested.numbers.function(218), None);
    assert!(tested.console.is_empty());
}

// spec FTEBI-36.1: every builtin of an extension that the server says it has is in its table
#[test]
fn extensions_name_builtins() {
    let frik = Extension::named(b"frik_FILE");
    assert!(frik.is_some_and(|frik| frik.builtins.contains(&"fopen")));
    let setting = frik.map(Extension::setting);
    assert_eq!(setting.as_deref(), Some("pr_ext_frik_file"));
    assert_eq!(Extension::named(b"FTE_QUAKE2_SERVER"), None);
}
