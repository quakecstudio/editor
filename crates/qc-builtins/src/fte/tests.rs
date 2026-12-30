// SPDX-License-Identifier: GPL-3.0-or-later

//! The numbers FTEQW gives its builtins (FTEBI-1).

use qc_progs::Game;

use super::{Function, Numbers, ProgramKind};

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
