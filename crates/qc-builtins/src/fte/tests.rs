// SPDX-License-Identifier: GPL-3.0-or-later

//! Which builtin each number of a program that FTEQW runs has.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qc_progs::{Function as ProgramFunction, Game, GameProfile, Progs, ProgsFile, write};

use super::buffers::{Buffer, Match, number_of};
use super::hash::{Tables, Value, ValueType};
use super::{Answer, Function, Logic, Mvdsv, Numbers, Offered, Rules, Taken, Unnamed};
use crate::engine_state::Cvars;
use crate::table;

/// The builtin of the program's own game that `answer` names, by its number.
fn games(answer: Answer) -> Option<u32> {
    match answer {
        Answer::Function { game, .. } => game,
        Answer::Missing => None,
    }
}

/// FTE's `function`, which the program's own game does not have.
fn ftes(function: Function) -> Answer {
    Answer::Function {
        function,
        game: None,
    }
}

/// The numbers of a program of `game` that names no builtin.
fn numbers(game: Game, rules: Rules) -> Numbers {
    let mut numbers = Numbers::new(game);
    numbers.reset(rules);
    numbers
}

// spec FTEBI-1.2: each number of id's own table is the same builtin on FTEQW
#[test]
fn a_games_own_builtins_keep_their_numbers() {
    let quake = numbers(Game::Quake, Rules::default());
    for number in (1..=table::BUILTIN_MAX_NUMBER).filter(|n| !table::is_fixme(*n)) {
        assert_eq!(games(quake.answer(number)), Some(number));
    }
    // `logfrag`, `infokey`, `stof` and `multicast` are QuakeWorld's 79 to 82.
    let quakeworld = numbers(Game::QuakeWorld, Rules::default());
    for number in 79..=82 {
        assert_eq!(games(quakeworld.answer(number)), Some(number));
    }
    let hexen2 = numbers(Game::Hexen2, Rules::default());
    // `SpawnTemp`
    assert_eq!(games(hexen2.answer(93)), Some(93));
    assert_eq!(quake.answer(93), ftes(Function::Registercvar));
}

// Not a statement: a number that is answered as the game's own is one that the game's own table has a
// builtin at, and `PF_Ignore`'s is not, whose number 39 is a gap of id's.
#[test]
fn no_number_is_answered_by_a_gap_of_the_games_table() {
    let rerelease = Rules {
        logic: Logic::Rerelease,
        ..Rules::default()
    };
    for (game, rules) in [
        (Game::Quake, Rules::default()),
        (Game::Quake, rerelease),
        (Game::QuakeWorld, Rules::default()),
    ] {
        let numbers = numbers(game, rules);
        for number in 1..=1023 {
            if let Some(own) = games(numbers.answer(number)) {
                assert!(!table::is_fixme(own), "{game:?} {number} is {own}");
            }
        }
    }
    let quake = numbers(Game::Quake, Rules::default());
    // `setsize` as the Quake of 1996's test release numbers it, and `getsoundtime`.
    assert_eq!(games(quake.answer(5)), Some(4));
    for number in [39, 533, 534, 666] {
        assert_eq!(quake.answer(number), ftes(Function::Ignore));
    }
}

// spec FTEBI-1.2: a number that no game's table has is the builtin that asks for it as an extension
// spec FTEBI-1.1: the numbers are 1 to 1023
#[test]
fn the_other_numbers_are_the_extensions() {
    for game in Game::ALL {
        let numbers = numbers(game, Rules::default());
        assert_eq!(numbers.answer(384), ftes(Function::Memalloc));
        assert_eq!(numbers.answer(0), Answer::Missing);
        assert_eq!(numbers.answer(1024), Answer::Missing);
        assert_eq!(numbers.answer(u32::MAX), Answer::Missing);
    }
    let quake = numbers(Game::Quake, Rules::default());
    assert_eq!(quake.answer(98), ftes(Function::FindFloat));
}

// spec FTEBI-1.2: two builtins ask for 532, so neither has it, but in QuakeWorld it is
// `precache_vwep_model`
#[test]
fn a_number_that_two_ask_for_is_neithers() {
    let quake = numbers(Game::Quake, Rules::default());
    assert_eq!(quake.answer(532), Answer::Missing);
    let quakeworld = numbers(Game::QuakeWorld, Rules::default());
    assert_eq!(quakeworld.answer(532), ftes(Function::PrecacheVwepModel));
}

// spec FTEBI-1.6: with `pr_compatabilitytest` a program has only its game's numbers
#[test]
fn extensions_may_wait_until_the_program_asks() {
    let rules = Rules {
        offered: Offered::Asked,
        ..Rules::default()
    };
    let numbers = numbers(Game::Quake, rules);
    assert_eq!(games(numbers.answer(1)), Some(1));
    assert_eq!(numbers.answer(98), Answer::Missing);
}

// spec FTEBI-1.6: a QuakeWorld program has MVDSV's builtins at MVDSV's numbers when
// `pr_imitatemvdsv` is set, and a program of another game never has
#[test]
fn a_quakeworld_program_may_have_mvdsvs_builtins() {
    let rules = Rules {
        mvdsv: Mvdsv::Imitated,
        ..Rules::default()
    };
    let mut quakeworld = Numbers::new(Game::QuakeWorld);
    let printed = quakeworld.reset(rules);
    assert!(printed.starts_with("Be aware that MVDSV does not follow standards."));
    assert_eq!(quakeworld.answer(98), ftes(Function::Strstr));
    let mut quake = Numbers::new(Game::Quake);
    assert_eq!(quake.reset(rules), "");
    assert_eq!(quake.answer(98), ftes(Function::FindFloat));
}

// spec FTEBI-1.6: a number that is taken goes to MVDSV's builtin, and with `pr_overridebuiltins` 0 it
// does not, which FTE reports, and it gives no builtin after that one its number
#[test]
fn a_taken_number_may_be_kept() {
    let rules = |taken| Rules {
        mvdsv: Mvdsv::Imitated,
        offered: Offered::Asked,
        taken,
        ..Rules::default()
    };
    let taken = |rules| {
        let mut numbers = Numbers::new(Game::QuakeWorld);
        assert!(numbers.remap(90, b"memalloc"));
        let printed = numbers.reset(rules);
        (numbers, printed)
    };
    let (numbers, _) = taken(rules(Taken::Replaced));
    assert_eq!(numbers.answer(90), ftes(Function::Strlen));
    let (numbers, printed) = taken(rules(Taken::Kept));
    assert_eq!(printed, "Failed to register all MVDSV builtins\n");
    assert_eq!(numbers.answer(89), ftes(Function::Strcat));
    assert_eq!(numbers.answer(90), ftes(Function::Memalloc));
    assert_eq!(numbers.answer(91), Answer::Missing);
}

// spec FTEBI-1.6: a program for the re-release has the re-release's builtins at its numbers, and no
// extension's
#[test]
fn a_program_for_the_rerelease_has_its_builtins() {
    let rules = Rules {
        logic: Logic::Rerelease,
        ..Rules::default()
    };
    let rerelease = numbers(Game::Quake, rules);
    assert_eq!(rerelease.answer(98), Answer::Missing);
    let own = numbers(Game::Quake, Rules::default());
    assert_ne!(rerelease.answer(90), own.answer(90));
    let same = Function::name(Function::Traceboxdp);
    assert_eq!(same, "tracebox");
    // `centerprint`, `bprint` and `sprint` are 73, 23 and 24 in id's table.
    for (number, own) in [(79, 79), (80, 80), (90, 73), (91, 23), (92, 24)] {
        assert_eq!(games(rerelease.answer(number)), Some(own));
    }
}

// spec FTEBI-1.4: a builtin that a program names takes the highest free number, before the game's
// builtins have theirs
#[test]
fn a_named_builtin_takes_the_highest_free_number() {
    let mut numbers = Numbers::new(Game::Quake);
    assert_eq!(numbers.map_named(b"memalloc"), Ok(1023));
    assert_eq!(numbers.map_named(b"memfree"), Ok(1022));
    assert_eq!(numbers.map_named(b"nothing_known"), Err(Unnamed::Unknown));
    // The table has the name for the menu's programs alone.
    assert_eq!(numbers.map_named(b"findchainflags"), Ok(1021));
    assert_eq!(numbers.map_named(b"fixme"), Err(Unnamed::Unknown));
    numbers.reset(Rules::default());
    assert_eq!(numbers.answer(1023), ftes(Function::Memalloc));
    assert_eq!(numbers.answer(1022), ftes(Function::Memfree));
}

// spec FTEBI-1.4: with every number taken a name has none
#[test]
fn a_named_builtin_may_find_no_number() {
    let mut numbers = Numbers::new(Game::Quake);
    for number in (1..1024).rev() {
        assert_eq!(numbers.map_named(b"memalloc"), Ok(number));
    }
    assert_eq!(numbers.map_named(b"memalloc"), Err(Unnamed::NoNumber));
    assert_eq!(numbers.answer(0), Answer::Missing);
}

// spec FTEBI-1.4: a builtin of the game's that a program names is the game's builtin
#[test]
fn a_named_builtin_of_the_games_is_the_games() {
    let mut numbers = Numbers::new(Game::Quake);
    let number = numbers.map_named(b"bprint").unwrap();
    numbers.reset(Rules::default());
    assert_eq!(games(numbers.answer(number)), Some(23));
}

// spec FTEBI-1.7: a line of `fte_bimap.txt` gives a number to a builtin, `fixme` takes it away, and a
// name that FTE does not have is refused
#[test]
fn a_game_may_change_the_numbers() {
    let mut numbers = numbers(Game::Quake, Rules::default());
    assert!(numbers.remap(5, b"memalloc"));
    assert_eq!(numbers.answer(5), ftes(Function::Memalloc));
    assert!(numbers.remap(1, b"fixme"));
    assert_eq!(numbers.answer(1), Answer::Missing);
    assert!(!numbers.remap(2, b"nothing_known"));
    assert_eq!(games(numbers.answer(2)), Some(2));
    let before = numbers.clone();
    for number in [-1, 0, 1024] {
        assert!(numbers.remap(number, b"memalloc"));
    }
    assert_eq!(numbers, before);
}

/// Whose rules a program of `game` is written for that has `functions`, each a name with its
/// `first_statement`.
fn logic(game: Game, functions: &[(&str, i32)]) -> Logic {
    let mut file = ProgsFile {
        functions: vec![ProgramFunction::default()],
        strings: vec![0],
        ..ProgsFile::default()
    };
    for (name, first_statement) in functions {
        file.functions.push(ProgramFunction {
            first_statement: *first_statement,
            s_name: i32::try_from(file.strings.len()).unwrap(),
            ..ProgramFunction::default()
        });
        file.strings.extend_from_slice(name.as_bytes());
        file.strings.push(0);
    }
    while !file.strings.len().is_multiple_of(4) {
        file.strings.push(0);
    }
    let bytes = write(&file).unwrap();
    Logic::of(&Progs::read(&bytes).unwrap(), game)
}

// spec FTEBI-1.6: a Quake program is the re-release's when it has `ex_centerprint` and no
// `centerprint`, or when every function that is builtin 90 has `centerprint` in its name
#[test]
fn a_rerelease_program_is_known_by_its_centerprint() {
    let cases: [(&[(&str, i32)], Logic); 8] = [
        (&[("ex_centerprint", 0)], Logic::Rerelease),
        (
            &[("ex_centerprint", 0), ("centerprint", -73)],
            Logic::Original,
        ),
        (&[("centerprint", -73)], Logic::Original),
        (&[("centerprint", -90)], Logic::Rerelease),
        (&[("my_CenterPrint2", -90)], Logic::Rerelease),
        (&[("tracebox", -90), ("centerprint", -90)], Logic::Original),
        (&[("centerprint", -90), ("tracebox", -90)], Logic::Original),
        (
            &[("centerprint", -90), ("centerprint2", -90)],
            Logic::Rerelease,
        ),
    ];
    for (functions, wanted) in cases {
        assert_eq!(logic(Game::Quake, functions), wanted, "{functions:?}");
    }
    let rereleases = [("centerprint", -90)];
    assert_eq!(logic(Game::QuakeWorld, &rereleases), Logic::Original);
    assert_eq!(logic(Game::Hexen2, &rereleases), Logic::Original);
}

// spec FTEBI-1.6: the settings that change the numbers, and what they are when nothing sets them
#[test]
fn settings_change_the_rules() {
    let bytes = write(&ProgsFile::default()).unwrap();
    let progs = Progs::read(&bytes).unwrap();
    let mut cvars = Cvars::of(GameProfile::own(Game::QuakeWorld));
    let rules = |cvars: &Cvars| Rules::of(&progs, Game::QuakeWorld, cvars);
    assert_eq!(rules(&cvars), Rules::default());
    for (name, value) in [
        ("pr_imitatemvdsv", "1"),
        ("pr_compatabilitytest", "1"),
        ("pr_overridebuiltins", "0"),
    ] {
        cvars.create(name, value);
    }
    let changed = Rules {
        logic: Logic::Original,
        mvdsv: Mvdsv::Imitated,
        offered: Offered::Asked,
        taken: Taken::Kept,
    };
    assert_eq!(rules(&cvars), changed);
    cvars.set("pr_imitatemvdsv", "-1");
    assert_eq!(rules(&cvars).mvdsv, Mvdsv::Not);
}

// spec FTEBI-6.1: a handle below the first is no buffer's
#[test]
fn a_number_below_the_first_is_none() {
    assert_eq!(number_of(3.0, 1.0), Some(2));
    assert_eq!(number_of(0.5, 1.0), Some(0));
    assert_eq!(number_of(0.0, 1.0), None);
    assert_eq!(number_of(-7.0, 0.0), None);
}

// spec FTEBI-6.2: the last place of a buffer is 1048576
#[test]
fn a_buffer_has_a_last_place() {
    let mut buffer = Buffer::default();
    assert_eq!(buffer.set(1_048_577, Vec::new()), None);
    assert_eq!(buffer.set(1_048_576, Vec::new()), Some(()));
}

// spec FTEBI-6.5: each number of `bufstr_find` compares in its own way
#[test]
fn each_number_compares_in_its_own_way() {
    let ways = [0, 1, 2, 3, 4, 5].map(Match::from_parm);
    let wanted = [
        Match::Pattern,
        Match::Exact,
        Match::Start,
        Match::End,
        Match::Within,
        Match::Pattern,
    ];
    assert_eq!(ways, wanted);
}

// spec FTEBI-7.6: table 0 cannot be destroyed, and outlives the program
#[test]
fn the_lasting_table_stays() {
    let mut tables = Tables::default();
    let text = Value::Text(b"text".to_vec());
    let table = tables.get_mut(0.0).unwrap();
    table.add(b"name".to_vec(), ValueType::STRING, text.clone());
    let made = tables.create(0, ValueType::VECTOR);
    assert!(tables.get_mut(made).is_some());
    tables.destroy(0.0);
    tables.end_program();
    assert_eq!(tables.get_mut(made), None);
    let table = tables.get_mut(0.0).unwrap();
    assert_eq!(table.get(b"name", None, 0), Some(&text));
}

// spec FTEBI-8.5: a builtin that a setting stands for gets its extension number
#[test]
fn a_setting_enables_a_builtin() {
    let mut numbers = Numbers::new(Game::Quake);
    assert_eq!(numbers.answer(99), Answer::Missing);
    let number = numbers.enable_extension("checkextension", Taken::Kept);
    assert_eq!(number, 99);
    assert_eq!(games(numbers.answer(99)), None);
    assert_ne!(numbers.answer(99), Answer::Missing);
    // Another builtin has the number.
    assert!(numbers.remap(99, b"random"));
    assert_eq!(numbers.enable_extension("checkextension", Taken::Kept), 0);
    assert_eq!(
        numbers.enable_extension("checkextension", Taken::Replaced),
        99
    );
    assert_eq!(numbers.enable_extension("makevectors", Taken::Kept), -1);
    assert_eq!(numbers.enable_extension("nothing", Taken::Kept), 0);
}

// spec FTEBI-36.4: a program may choose the number of a builtin, but none that the engine has not
#[test]
fn a_program_chooses_a_number_that_the_engine_has() {
    let mut numbers = numbers(Game::Quake, Rules::default());
    let past = numbers.functions.len();
    for (number, is_given) in [(past - 1, true), (past, false), (past + 1, false)] {
        let number = i32::try_from(number).unwrap();
        let given = numbers.enable_at(b"memalloc", number, Taken::Replaced);
        assert_eq!(given, is_given, "{number}");
    }
    assert!(!numbers.enable_at(b"memalloc", -1, Taken::Replaced));
}
