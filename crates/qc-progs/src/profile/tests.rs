// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use super::GameProfile;
use crate::{Definitions, Engine, Format, Game, Progs, ProgsFile, ReadOptions, Statement, write};

fn profile(game: Game, engine: Engine) -> GameProfile {
    GameProfile::new(game, engine).unwrap()
}

/// The three games on FTEQW, and vkQuake: every pair whose engine changes a value.
const FTE_QUAKE: (Game, Engine) = (Game::Quake, Engine::Fteqw);
const FTE_QW: (Game, Engine) = (Game::QuakeWorld, Engine::Fteqw);
const FTE_H2: (Game, Engine) = (Game::Hexen2, Engine::Fteqw);
const VKQUAKE: (Game, Engine) = (Game::Quake, Engine::VkQuake);
const QWSV: (Game, Engine) = (Game::QuakeWorld, Engine::QuakeWorld);
const UHEXEN2: (Game, Engine) = (Game::Hexen2, Engine::Hexen2);

/// Checks `value` over every pair: `usual` but at the pairs `others` names.
fn holds<T: Copy + PartialEq + core::fmt::Debug>(
    value: impl Fn(GameProfile) -> T,
    usual: T,
    others: &[((Game, Engine), T)],
) {
    for pair in GameProfile::all() {
        let named = others
            .iter()
            .find(|((game, engine), _)| profile(*game, *engine) == pair);
        let expected = named.map_or(usual, |(_, other)| *other);
        assert_eq!(value(pair), expected, "{pair:?}");
    }
}

// spec ENGT-3.16: the eleven pairs, each game's in the order of ENGT-3.14
#[test]
fn eleven_pairs_are_played() {
    let pairs: Vec<(Game, Engine)> = GameProfile::all().map(|p| (p.game(), p.engine())).collect();
    let mut expected: Vec<(Game, Engine)> = [
        Engine::Vanilla,
        Engine::QuakeSpasm,
        Engine::Ironwail,
        Engine::VkQuake,
        Engine::Fteqw,
        Engine::DarkPlaces,
        Engine::Kex,
    ]
    .map(|engine| (Game::Quake, engine))
    .to_vec();
    expected.extend([FTE_QW, QWSV, FTE_H2, UHEXEN2]);
    assert_eq!(pairs, expected);
}

// spec ENGT-3.16: a pair no engine plays is refused with an error that names both
#[test]
fn a_pair_no_engine_plays_is_refused() {
    let refused = GameProfile::new(Game::Hexen2, Engine::QuakeSpasm).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "the QuakeSpasm engine does not play Hexen II"
    );
    let refused = GameProfile::new(Game::Quake, Engine::QuakeWorld).unwrap_err();
    assert_eq!(
        (refused.game, refused.engine),
        (Game::Quake, Engine::QuakeWorld)
    );
}

// spec ENGT-3.16: each game's own engine plays it, and the default is Quake on id's
#[test]
fn each_game_has_an_engine_of_its_own() {
    let own = Game::ALL.map(|game| GameProfile::own(game).engine());
    assert_eq!(own, [Engine::Vanilla, Engine::QuakeWorld, Engine::Hexen2]);
    for game in Game::ALL {
        let own = GameProfile::own(game);
        assert_eq!(GameProfile::new(game, own.engine()), Ok(own));
    }
    assert_eq!(GameProfile::default(), GameProfile::own(Game::Quake));
}

// spec FTEVM-1.1: only FTEQW runs FTE's opcodes, whatever the game
#[test]
fn only_fteqw_runs_ftes_vm() {
    let fte = [(FTE_QUAKE, true), (FTE_QW, true), (FTE_H2, true)];
    holds(GameProfile::runs_fte_vm, false, &fte);
}

// spec LIMIT-5.1, QW-3.1, H2-2.3, BUILTIN-18.1, FTEBI-1.1: the builtin numbers of each table
#[test]
fn builtin_tables() {
    holds(
        GameProfile::num_builtins,
        Some(79),
        &[
            (VKQUAKE, None),
            (QWSV, Some(83)),
            (UHEXEN2, Some(114)),
            (FTE_QUAKE, Some(1024)),
            (FTE_QW, Some(1024)),
            (FTE_H2, Some(1024)),
        ],
    );
}

// spec LIMIT-4.1, H2-3.2, BUILTIN-18.26, FTEVM-15.7: the runaway count of each engine
#[test]
fn runaway_counts() {
    holds(
        GameProfile::runaway,
        100_000,
        &[
            (VKQUAKE, 0x0100_0001),
            (UHEXEN2, 100_001),
            (FTE_QUAKE, 100_000_000),
            (FTE_QW, 100_000_000),
            (FTE_H2, 100_000_000),
        ],
    );
}

// spec BUILTIN-18.40: vkQuake writes longer angles and coordinates
#[test]
fn message_value_sizes() {
    holds(GameProfile::angle_bytes, 1, &[(VKQUAKE, 2)]);
    holds(GameProfile::coord_bytes, 2, &[(VKQUAKE, 4)]);
}

// spec BUILTIN-13.3, BUILTIN-18.40, QW-3.10, H2-4.12: the message buffers
#[test]
fn message_buffer_sizes() {
    let games = [
        (QWSV, 1450),
        (FTE_QW, 1450),
        (UHEXEN2, 16_384),
        (FTE_H2, 16_384),
    ];
    let with = |vkquake| [&games[..], &[(VKQUAKE, vkquake)]].concat();
    holds(GameProfile::max_datagram, 1024, &with(64_000));
    holds(GameProfile::signon_size, 8192, &with(31_500));
}

// spec LIMIT-6.2, H2-4.8, BUILTIN-18.3, FTEBI-2.2: the precache lists
#[test]
fn precache_list_sizes() {
    let with = |vkquake, fte| {
        [
            (UHEXEN2, 512),
            (VKQUAKE, vkquake),
            (FTE_QUAKE, fte),
            (FTE_QW, fte),
            (FTE_H2, fte),
        ]
    };
    holds(GameProfile::max_models, 256, &with(8192, 16384));
    holds(GameProfile::max_sounds, 256, &with(2048, 4096));
}

// spec ENGT-3.16: each engine is given the first game it plays
#[test]
fn an_engines_first_game() {
    for engine in Engine::ALL {
        let first = GameProfile::all().find(|profile| profile.engine() == engine);
        assert_eq!(Some(GameProfile::first_of(engine)), first);
    }
}

/// The header CRC of a program whose system definitions are no game's.
const NO_GAMES_CRC: i32 = 1;

/// The game and engine of a Quake folder whose program has the header CRC `crc`, the format
/// `format` and one statement of the opcode `op`.
fn found(crc: i32, format: Format, op: u32) -> (Game, Engine) {
    let bytes = write(&ProgsFile {
        format,
        crc,
        statements: vec![Statement {
            op,
            ..Statement::default()
        }],
        ..ProgsFile::default()
    })
    .unwrap();
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let profile = GameProfile::of_program(Game::Quake, &progs);
    (profile.game(), profile.engine())
}

// spec ENGT-6.8: the engines the host has rules for, the others playing as id's
#[test]
fn engines_with_play_of_their_own() {
    let as_ids = [
        Engine::QuakeSpasm,
        Engine::Ironwail,
        Engine::DarkPlaces,
        Engine::Kex,
    ]
    .map(|engine| ((Game::Quake, engine), false));
    holds(GameProfile::has_own_play, true, &as_ids);
}

// spec ENGT-6.1, ENGT-6.2: a program in either of FTE's formats is FTEQW's with id's opcodes
// alone, as the game its CRC names; uHexen2's version 7 is no sign
#[test]
fn ftes_format_is_a_sign() {
    let quake = Definitions::Quake.header_crc();
    let hexen2 = Definitions::Hexen2V112.header_crc();
    for format in [Format::Fte16, Format::Fte32] {
        assert_eq!(found(quake, format, 0), FTE_QUAKE);
        assert_eq!(
            found(Definitions::QuakeWorld.header_crc(), format, 0),
            FTE_QW
        );
        assert_eq!(found(NO_GAMES_CRC, format, 0), FTE_QUAKE);
    }
    for format in [Format::V6, Format::Uhexen2] {
        assert_eq!(found(quake, format, 0), (Game::Quake, Engine::Vanilla));
        assert_eq!(found(hexen2, format, 0), UHEXEN2);
    }
}

// spec ENGT-6.3: the first opcode past a game's own is a sign, and its last is none
#[test]
fn an_opcode_past_the_games_own_is_a_sign() {
    let own = (Game::Quake, Engine::Vanilla);
    let quake = Definitions::Quake.header_crc();
    assert_eq!(found(quake, Format::V6, 65), own);
    assert_eq!(found(quake, Format::V6, 66), FTE_QUAKE);
    let quake_world = Definitions::QuakeWorld.header_crc();
    assert_eq!(found(quake_world, Format::V6, 65), QWSV);
    assert_eq!(found(quake_world, Format::V6, 66), FTE_QW);
    let hexen2 = Definitions::Hexen2V112.header_crc();
    assert_eq!(found(hexen2, Format::V6, 104), UHEXEN2);
    assert_eq!(found(hexen2, Format::V6, 105), FTE_H2);
}

// spec ENGT-6.4: with a CRC of no game, as HexenWorld's programs have, Hexen II's opcodes are no
// sign
#[test]
fn hexen_worlds_opcodes_are_no_sign() {
    let own = (Game::Quake, Engine::Vanilla);
    for op in [66, 104] {
        assert_eq!(found(NO_GAMES_CRC, Format::V6, op), own);
    }
    assert_eq!(found(NO_GAMES_CRC, Format::V6, 105), FTE_QUAKE);
}

// spec ENGT-6.7: a program that declares a builtin past id's, as Arcane Dimensions does, is id's
#[test]
fn a_builtin_is_no_sign() {
    let bytes = write(&ProgsFile {
        functions: vec![crate::Function {
            first_statement: -400,
            ..crate::Function::default()
        }],
        strings: vec![0],
        ..ProgsFile::default()
    })
    .unwrap();
    let progs = Progs::read(&bytes).unwrap();
    let own = GameProfile::own(Game::Quake);
    assert_eq!(GameProfile::of_program(Game::Quake, &progs), own);
}

// spec FTEBI-53.1, FS-7.1: FTE alone finds and starts a game in its own way, whichever game it is
#[test]
fn only_fte_starts_a_game_as_fte_does() {
    for engine in Engine::ALL {
        for game in [Game::Quake, Game::QuakeWorld, Game::Hexen2] {
            if let Ok(profile) = GameProfile::new(game, engine) {
                assert_eq!(
                    profile.starts_as_fte(),
                    engine == Engine::Fteqw,
                    "{engine:?}"
                );
            }
        }
    }
}
