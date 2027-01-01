// SPDX-License-Identifier: GPL-3.0-or-later

//! Unit tests for the EDICT-8 port: the `COM_Parse` tokenizer, the value conversions and the
//! inhibition test, each citing the statement it pins.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    reason = "test code: a failed unwrap, index, panic or overflow is a failed test"
)]

use qc_edict::EdictNumber;
use qc_progs::Definitions;

use crate::offsets::{FieldOffset, GlobalOffset};
use qc_types::{Etype, Slot};

/// Quake's `spawnflags` field slot (EDICT-3.1), where the recording host keeps the field.
const SPAWNFLAGS_SLOT: usize = 89;

/// Quake's inhibition at `deathmatch` and the easy skill.
const fn quake(deathmatch: Deathmatch) -> Inhibit {
    Inhibit::Quake {
        deathmatch,
        skill: 0,
    }
}

/// Whether Quake's inhibition at `deathmatch` and `skill` frees an entity with `spawnflags`.
fn inhibited(spawnflags: f32, deathmatch: Deathmatch, skill: i32) -> bool {
    Inhibit::Quake { deathmatch, skill }.inhibits(spawnflags)
}

use super::{
    Deathmatch, EDICT_SPAWNFLAG_NOT_DEATHMATCH, EDICT_SPAWNFLAG_NOT_EASY, EDICT_SPAWNFLAG_NOT_HARD,
    EDICT_SPAWNFLAG_NOT_MEDIUM, EdictPlace, FieldDef, Inhibit, LoadError, ParseRules, Parser,
    SpawnError, SpawnHost, Token, c_atof, c_atoi, load_from_file,
};
use super::{Hexen2Play, Music, MusicKey, PlayerClass, hexen2_skill};

/// Collects every token id's `COM_Parse` yields from `data`, up to `End`.
fn tokens(data: &[u8]) -> Vec<Vec<u8>> {
    let mut parser = Parser::new(data, ParseRules::Quake);
    let mut out = Vec::new();
    while let Token::Word(word) = parser.next_token() {
        out.push(word);
    }
    out
}

// spec EDICT-8.8: COM_Parse reads `{`, keys and values, and `}` as single tokens and words.
#[test]
fn com_parse_reads_an_entity_block() {
    let data = b"{\n\"classname\" \"info_player_start\"\n\"angle\" \"90\"\n}\n";
    let got = tokens(data);
    let expected: Vec<&[u8]> = vec![
        b"{",
        b"classname",
        b"info_player_start",
        b"angle",
        b"90",
        b"}",
    ];
    assert_eq!(got.len(), expected.len());
    for (a, b) in got.iter().zip(expected) {
        assert_eq!(a.as_slice(), b);
    }
}

// spec EDICT-8.8: a `//` comment is skipped; a quoted string keeps its spaces; a single
// character `{` `}` is its own token.
#[test]
fn com_parse_skips_comments_and_keeps_quoted_spaces() {
    let data = b"// a comment\n{ \"a b\" }";
    let got = tokens(data);
    assert_eq!(got[0].as_slice(), b"{");
    assert_eq!(got[1].as_slice(), b"a b");
    assert_eq!(got[2].as_slice(), b"}");
}

// spec EDICT-8.8: a quoted string ended by the text (no closing quote) is still a token; a NUL
// byte ends the text, as the lump's trailing NUL does.
#[test]
fn com_parse_ends_at_the_text_or_a_nul() {
    assert_eq!(tokens(b"\"unterminated"), vec![b"unterminated".to_vec()]);
    // A NUL ends the text: what follows it is not read.
    assert_eq!(tokens(b"word\0more"), vec![b"word".to_vec()]);
}

// spec EDICT-8.2: C atof reads a leading sign, digits, one dot and an optional exponent.
#[test]
fn c_atof_reads_a_decimal() {
    assert_eq!(c_atof(b"1.5"), 1.5);
    assert_eq!(c_atof(b"-2"), -2.0);
    assert_eq!(c_atof(b"  3.25"), 3.25);
    assert_eq!(c_atof(b"1e2"), 100.0);
    assert_eq!(c_atof(b"1.2.3"), 1.2);
    assert_eq!(c_atof(b"abc"), 0.0);
    assert_eq!(c_atof(b""), 0.0);
}

// spec EDICT-8.2: an entity key value is atoi(value): a leading sign and digits, stopping at
// the first non-digit.
#[test]
fn c_atoi_reads_an_integer() {
    assert_eq!(c_atoi(b"3"), 3);
    assert_eq!(c_atoi(b"-7"), -7);
    assert_eq!(c_atoi(b"12x"), 12);
    assert_eq!(c_atoi(b"x"), 0);
    assert_eq!(c_atoi(b""), 0);
}

// spec EDICT-8.4: deathmatch inhibits SPAWNFLAG_NOT_DEATHMATCH; skill 0/1/2 inhibit
// NOT_EASY/NOT_MEDIUM/NOT_HARD.
#[test]
fn inhibition_follows_the_skill_and_deathmatch_flags() {
    let dm = EDICT_SPAWNFLAG_NOT_DEATHMATCH as f32;
    assert!(inhibited(dm, Deathmatch::On, 0));
    assert!(!inhibited(dm, Deathmatch::Off, 0));
    assert!(inhibited(
        EDICT_SPAWNFLAG_NOT_EASY as f32,
        Deathmatch::Off,
        0
    ));
    assert!(inhibited(
        EDICT_SPAWNFLAG_NOT_MEDIUM as f32,
        Deathmatch::Off,
        1
    ));
    assert!(inhibited(
        EDICT_SPAWNFLAG_NOT_HARD as f32,
        Deathmatch::Off,
        2
    ));
    assert!(inhibited(
        EDICT_SPAWNFLAG_NOT_HARD as f32,
        Deathmatch::Off,
        3
    ));
    // Easy skill does not inhibit a NOT_HARD-only entity.
    assert!(!inhibited(
        EDICT_SPAWNFLAG_NOT_HARD as f32,
        Deathmatch::Off,
        0
    ));
}

/// A tiny host that records the fields it was told to write, for the pure loader tests.
#[derive(Default)]
struct RecordingHost {
    /// (edict, field, value) in write order.
    writes: Vec<(usize, usize, Slot)>,
    /// The next engine-string value to hand out (-1, -2, ...).
    next_string: i32,
    /// The function names the host knows, and their indices.
    functions: Vec<(&'static [u8], i32)>,
    /// The field names the host knows, and their (slot, type).
    fields: Vec<(&'static [u8], usize, Etype)>,
    /// How many edicts have been allocated (for the number to hand out).
    allocated: usize,
    /// Spawn and free calls, for the test to check.
    spawned: Vec<usize>,
    freed: Vec<usize>,
}

impl SpawnHost for RecordingHost {
    fn allocate(&mut self, place: EdictPlace) -> Result<EdictNumber, SpawnError> {
        if place == EdictPlace::World {
            Ok(EdictNumber::WORLD)
        } else {
            self.allocated += 1;
            Ok(EdictNumber::new(self.allocated))
        }
    }
    fn edict_value(&self, number: i32) -> Result<i32, SpawnError> {
        // EDICT-1.5, EDICT-1.7 with 105 field slots: an edict is 516 bytes, 600 of them.
        if (0..600).contains(&number) {
            Ok(number * 516)
        } else {
            Err(SpawnError::BadEdictNumber { number })
        }
    }
    fn find_field(&self, name: &[u8]) -> Option<FieldDef> {
        self.fields
            .iter()
            .find(|(n, _, _)| *n == name)
            .map(|&(_, slot, etype)| FieldDef {
                slot,
                kind: etype.into(),
            })
    }
    fn find_function(&self, name: &[u8]) -> Option<i32> {
        self.functions
            .iter()
            .find(|(n, _)| *n == name)
            .map(|&(_, index)| index)
    }
    fn definitions(&self) -> Definitions {
        Definitions::Quake
    }

    fn global(&self, _slot: GlobalOffset) -> Option<Slot> {
        Some(Slot::ZERO)
    }
    fn set_field(&mut self, edict: EdictNumber, field: FieldOffset, value: Slot) {
        self.writes.push((edict.index(), field.index(), value));
    }
    fn make_string(&mut self, _text: Vec<u8>) -> i32 {
        self.next_string -= 1;
        self.next_string + 1
    }
    fn spawnflags(&self, _edict: EdictNumber) -> f32 {
        // Read the spawnflags from the recorded writes (Quake's spawnflags slot).
        self.writes
            .iter()
            .rev()
            .find(|(_, field, _)| *field == SPAWNFLAGS_SLOT)
            .map_or(0.0, |(_, _, value)| value.as_f32())
    }
    fn spawn(&mut self, edict: EdictNumber, _function: i32) -> Result<(), qc_vm::RunError> {
        self.spawned.push(edict.index());
        Ok(())
    }
    fn flush_signon(&mut self) -> Result<(), SpawnError> {
        Ok(())
    }
    fn free(&mut self, edict: EdictNumber) {
        self.freed.push(edict.index());
    }
}

// spec EDICT-8.2: the `angle` key is renamed `angles` and its value v becomes `0 v 0`.
#[test]
fn angle_key_is_renamed_and_expanded() {
    let mut host = RecordingHost {
        functions: vec![(b"worldspawn", 1)],
        fields: vec![
            (b"classname", 28, Etype::String),
            (b"angles", 19, Etype::Vector),
        ],
        ..RecordingHost::default()
    };
    let data = b"{\n\"classname\" \"worldspawn\"\n\"angle\" \"90\"\n}\n";
    load_from_file(&mut host, data, quake(Deathmatch::Off)).expect("loads");
    // angles is a vector field at slot 19; the value "0 90 0" writes 0, 90, 0.
    let angles: Vec<f32> = host
        .writes
        .iter()
        .filter(|(_, field, _)| (19..=21).contains(field))
        .map(|(_, _, v)| v.as_f32())
        .collect();
    assert_eq!(angles, vec![0.0, 90.0, 0.0]);
    assert_eq!(host.spawned, vec![0]);
}

// spec EDICT-8.5: an entity with no classname is freed, not spawned.
#[test]
fn classless_entity_is_freed() {
    let mut host = RecordingHost {
        fields: vec![(b"targetname", 91, Etype::String)],
        ..RecordingHost::default()
    };
    let data = b"{\n\"targetname\" \"x\"\n}\n";
    load_from_file(&mut host, data, quake(Deathmatch::Off)).expect("loads");
    assert!(host.spawned.is_empty());
    assert_eq!(host.freed, vec![0]);
}

// spec EDICT-8.8: text that is not `{` where an entity should start is a parse error.
#[test]
fn non_brace_start_is_an_error() {
    let mut host = RecordingHost::default();
    let err = load_from_file(&mut host, b"oops", quake(Deathmatch::Off)).unwrap_err();
    match err {
        LoadError::Spawn(SpawnError::ExpectedBrace { token }) => assert_eq!(token, b"oops"),
        other => panic!("expected ExpectedBrace, got {other:?}"),
    }
}

// spec EDICT-8.8: running out of text inside an entity is an EOF error.
#[test]
fn eof_in_entity_is_an_error() {
    let mut host = RecordingHost::default();
    let err = load_from_file(&mut host, b"{\n\"classname\"", quake(Deathmatch::Off)).unwrap_err();
    assert!(matches!(err, LoadError::Spawn(SpawnError::EofInEntity)));
    assert_eq!(err.to_string(), SpawnError::EofInEntity.to_string());
}

// spec EDICT-8.8: a `}` where a value should be is a closing-brace-without-data error.
#[test]
fn brace_without_data_is_an_error() {
    let mut host = RecordingHost {
        fields: vec![(b"classname", 28, Etype::String)],
        ..RecordingHost::default()
    };
    let err =
        load_from_file(&mut host, b"{\n\"classname\" }\n", quake(Deathmatch::Off)).unwrap_err();
    assert!(matches!(
        err,
        LoadError::Spawn(SpawnError::BraceWithoutData)
    ));
}

// spec EDICT-8.2: an unknown function or field name in a typed key is a parse error.
#[test]
fn unknown_function_key_is_a_parse_error() {
    let mut host = RecordingHost {
        // "touch" is a function field; its value names a function the host does not know.
        fields: vec![(b"touch", 42, Etype::Function)],
        ..RecordingHost::default()
    };
    let err = load_from_file(
        &mut host,
        b"{\n\"touch\" \"nope\"\n}\n",
        quake(Deathmatch::Off),
    )
    .unwrap_err();
    assert!(matches!(err, LoadError::Spawn(SpawnError::ParseError)));
}

// spec EDICT-8.2: a key starting with `_` is ignored.
#[test]
fn underscore_key_is_ignored() {
    let mut host = RecordingHost {
        functions: vec![(b"worldspawn", 1)],
        fields: vec![(b"classname", 28, Etype::String)],
        ..RecordingHost::default()
    };
    let data = b"{\n\"classname\" \"worldspawn\"\n\"_comment\" \"ignored\"\n}\n";
    load_from_file(&mut host, data, quake(Deathmatch::Off)).expect("loads");
    // No field write for the `_comment` key; only the classname string was written.
    assert!(host.writes.iter().all(|(_, field, _)| *field == 28));
}

// spec EDICT-8.7: with the clock at 1, an inhibited entity is handled before the next
// allocation; here the inhibited entity is freed so a later entity can reuse its slot.
#[test]
fn an_inhibited_entity_is_freed() {
    let mut host = RecordingHost {
        functions: vec![(b"worldspawn", 1), (b"item_key", 2)],
        fields: vec![
            (b"classname", 28, Etype::String),
            (b"spawnflags", SPAWNFLAGS_SLOT, Etype::Float),
        ],
        ..RecordingHost::default()
    };
    // deathmatch on; the item_key has SPAWNFLAG_NOT_DEATHMATCH, so it is freed (EDICT-8.4).
    let data = b"{\n\"classname\" \"worldspawn\"\n}\n{\n\"classname\" \"item_key\"\n\"spawnflags\" \"2048\"\n}\n";
    load_from_file(&mut host, data, quake(Deathmatch::On)).expect("loads");
    assert_eq!(host.spawned, vec![0]);
    assert_eq!(host.freed, vec![1]);
}

/// A host that knows `worldspawn` and `fields`, after loading `data` with deathmatch off.
fn loaded(data: &[u8], fields: Vec<(&'static [u8], usize, Etype)>) -> RecordingHost {
    let mut host = RecordingHost {
        functions: vec![(b"worldspawn", 1)],
        fields,
        ..RecordingHost::default()
    };
    load_from_file(&mut host, data, quake(Deathmatch::Off)).expect("loads");
    host
}

/// The `(field, value)` writes of `host` other than the classname's (slot 28).
fn non_classname_writes(host: &RecordingHost) -> Vec<(usize, Slot)> {
    host.writes
        .iter()
        .filter(|(_, field, _)| *field != 28)
        .map(|&(_, field, value)| (field, value))
        .collect()
}

// spec EDICT-8.3: a vector value with fewer than three components gets 0 for the missing ones.
#[test]
fn a_short_vector_value_reads_zero_for_the_missing_components() {
    for (value, want) in [
        ("1 2", [1.0, 2.0, 0.0]),
        ("5", [5.0, 0.0, 0.0]),
        ("", [0.0, 0.0, 0.0]),
    ] {
        let data = format!("{{\n\"classname\" \"worldspawn\"\n\"origin\" \"{value}\"\n}}\n");
        let fields = vec![
            (b"classname".as_slice(), 28, Etype::String),
            (b"origin".as_slice(), 10, Etype::Vector),
        ];
        let host = loaded(data.as_bytes(), fields);
        let got: Vec<(usize, f32)> = non_classname_writes(&host)
            .iter()
            .map(|&(field, value)| (field, value.as_f32()))
            .collect();
        assert_eq!(
            got,
            [(10, want[0]), (11, want[1]), (12, want[2])],
            "{value:?}"
        );
    }
}

// spec EDICT-8.2: the `light` key is renamed `light_lev`.
#[test]
fn light_key_is_renamed_light_lev() {
    let fields = vec![
        (b"classname".as_slice(), 28, Etype::String),
        (b"light".as_slice(), 100, Etype::Float),
        (b"light_lev".as_slice(), 101, Etype::Float),
    ];
    let host = loaded(
        b"{\n\"classname\" \"worldspawn\"\n\"light\" \"300\"\n}\n",
        fields,
    );
    assert_eq!(non_classname_writes(&host), [(101, Slot::from_f32(300.0))]);
}

// spec EDICT-8.2: trailing spaces are removed from a key, so `"health  "` names `health` and
// `"classname "` the classname that finds the spawn function.
#[test]
fn trailing_spaces_are_trimmed_from_a_key() {
    let fields = vec![
        (b"classname".as_slice(), 28, Etype::String),
        (b"health".as_slice(), 48, Etype::Float),
    ];
    let host = loaded(
        b"{\n\"classname \" \"worldspawn\"\n\"health  \" \"25\"\n}\n",
        fields,
    );
    assert_eq!(non_classname_writes(&host), [(48, Slot::from_f32(25.0))]);
    assert_eq!(host.spawned, vec![0]);
}

// spec EDICT-8.2: an entity key's value is the entity value of edict atoi(value), not the
// number itself (EDICT-1.5).
#[test]
fn an_entity_key_stores_the_entity_value() {
    let fields = vec![
        (b"classname".as_slice(), 28, Etype::String),
        (b"owner".as_slice(), 95, Etype::Entity),
    ];
    let host = loaded(
        b"{\n\"classname\" \"worldspawn\"\n\"owner\" \"3\"\n}\n",
        fields,
    );
    // RecordingHost's edicts are 516 bytes (EDICT-1.1 with 105 fields).
    assert_eq!(non_classname_writes(&host), [(95, Slot::from_i32(3 * 516))]);
}

// spec QW-15.12: QuakeWorld's `ED_LoadFromFile` reads `{ } ( ) ' :` inside a word as part of it
#[test]
fn quakeworld_com_parse_has_no_single_characters() {
    let mut parser = Parser::new(b"{ a:b(c)'d' }", ParseRules::QuakeWorld);
    let mut got = Vec::new();
    while let Token::Word(word) = parser.next_token() {
        got.push(word);
    }
    assert_eq!(got, [b"{".to_vec(), b"a:b(c)'d'".to_vec(), b"}".to_vec()]);
}

/// Whether Hexen II's inhibition playing `play` at `skill` frees an entity with `flags`.
fn hexen2_inhibited(flags: i32, play: Hexen2Play, skill: i32) -> bool {
    #[expect(clippy::cast_precision_loss, reason = "test code: small flag values")]
    let spawnflags = flags as f32;
    Inhibit::Hexen2 { play, skill }.inhibits(spawnflags)
}

// spec H2-13.8: Hexen II's flags: deathmatch, coop or single player and the class, then the
// skill, 2 and more reading NOT_HARD; the Demoness reads the Necromancer's flag, and a class
// out of range none
#[test]
fn hexen2_inhibition_reads_its_own_flags() {
    let single = |class| Hexen2Play::Single(PlayerClass::new(class));
    assert!(hexen2_inhibited(0x8000, Hexen2Play::Deathmatch, 1));
    assert!(!hexen2_inhibited(0x8000, Hexen2Play::Coop, 1));
    assert!(hexen2_inhibited(0x10000, Hexen2Play::Coop, 1));
    assert!(!hexen2_inhibited(0x10000, single(1), 1));
    assert!(hexen2_inhibited(0x20000, single(1), 1));
    assert!(!hexen2_inhibited(0x20000, Hexen2Play::Deathmatch, 1));
    for (class, flag) in [(1, 0x100), (2, 0x200), (3, 0x400), (4, 0x800), (5, 0x400)] {
        assert!(hexen2_inhibited(flag, single(class), 1), "{class}");
        assert!(!hexen2_inhibited(flag, Hexen2Play::Coop, 1), "{class}");
        let other = if class == 1 { 2 } else { 1 };
        assert!(!hexen2_inhibited(flag, single(other), 1), "{class}");
    }
    assert!(!hexen2_inhibited(0xf00, single(0), 1));
    assert!(!hexen2_inhibited(0xf00, single(6), 1));
    assert!(
        !hexen2_inhibited(0x40000, single(5), 1),
        "SPAWNFLAG_NOT_DEMON is not read"
    );
    for (skill, flag) in [(0, 0x1000), (1, 0x2000), (2, 0x4000), (4, 0x4000)] {
        assert!(
            hexen2_inhibited(flag, Hexen2Play::Deathmatch, skill),
            "{skill}"
        );
        assert!(
            !hexen2_inhibited(0x7000 & !flag, Hexen2Play::Deathmatch, skill),
            "{skill}"
        );
    }
    // Quake's skill flags are Hexen II's class flags.
    assert!(!hexen2_inhibited(256, Hexen2Play::Coop, 0));
}

// spec H2-13.8: Hexen II's skill is the setting truncated, clamped to 0 to 4
#[test]
fn hexen2_skill_truncates() {
    assert_eq!(hexen2_skill(1.9), 1);
    assert_eq!(hexen2_skill(-0.5), 0);
    assert_eq!(hexen2_skill(-3.0), 0);
    assert_eq!(hexen2_skill(4.0), 4);
    assert_eq!(hexen2_skill(9.0), 4);
}

// spec H2-13.4: MIDI and CD in any case; a MIDI name keeps 127 bytes; a CD track is the low
// byte of atoi
#[test]
fn hexen2_music_keys() {
    assert_eq!(MusicKey::named(b"MIDI"), Some(MusicKey::Midi));
    assert_eq!(MusicKey::named(b"mIdI"), Some(MusicKey::Midi));
    assert_eq!(MusicKey::named(b"cd"), Some(MusicKey::Cd));
    assert_eq!(MusicKey::named(b"cdtrack"), None);
    assert_eq!(MusicKey::named(b"MID"), None);
    let mut music = Music::default();
    assert_eq!((music.midi_name(), music.cd_track()), (&b""[..], 0));
    let long = vec![b'm'; 200];
    music.set(MusicKey::Midi, &long);
    assert_eq!(music.midi_name(), &long[..127]);
    music.set(MusicKey::Midi, b"casa1");
    assert_eq!(music.midi_name(), b"casa1");
    for (text, track) in [(&b"300"[..], 44), (b"-1", 255), (b"7x", 7), (b"x", 0)] {
        music.set(MusicKey::Cd, text);
        assert_eq!(music.cd_track(), track);
    }
}

// spec H2-29.2: the classes go Paladin, Crusader, Necromancer, Assassin and round again, from
// the first player's; the Demoness or no class counts as the Paladin, and none is given her
#[test]
fn classes_are_given_in_turn() {
    let turn = |first: i32| -> Vec<i32> {
        (0..6)
            .map(|places| PlayerClass::new(first).in_turn(places).number())
            .collect()
    };
    assert_eq!(turn(1), [1, 2, 3, 4, 1, 2]);
    assert_eq!(turn(3), [3, 4, 1, 2, 3, 4]);
    assert_eq!(turn(5), [1, 2, 3, 4, 1, 2], "the Demoness");
    assert_eq!(turn(0), [1, 2, 3, 4, 1, 2], "no class");
    assert_eq!(PlayerClass::ASSASSIN.number(), 4);
    assert_eq!(
        PlayerClass::PALADIN.in_turn(usize::MAX).number(),
        4,
        "the last slot wraps"
    );
}

// spec FTEVM-19.2: each number type is read as C reads a number in base 0, held to a long's range,
// and a type with no value is not read
#[test]
fn ftes_numbers_are_read_as_c_reads_them() {
    use super::number;
    use qc_types::{Number, NumberType};
    for (kind, text, value) in [
        (NumberType::Integer, " -12x", Number::Integer(-12)),
        (NumberType::Integer, "0x10", Number::Integer(16)),
        (NumberType::Integer, "010", Number::Integer(8)),
        (NumberType::Integer, "", Number::Integer(0)),
        (NumberType::Integer, "2147483648", Number::Integer(i32::MIN)),
        (
            NumberType::Integer,
            "99999999999999999999",
            Number::Integer(-1),
        ),
        (NumberType::Uint, "-1", Number::Uint(u32::MAX)),
        (NumberType::Uint, "+4294967295", Number::Uint(u32::MAX)),
        (
            NumberType::Int64,
            "9223372036854775808",
            Number::Int64(i64::MAX),
        ),
        (
            NumberType::Int64,
            "-9223372036854775809",
            Number::Int64(i64::MIN),
        ),
        (
            NumberType::Uint64,
            "18446744073709551616",
            Number::Uint64(u64::MAX),
        ),
        (NumberType::Uint64, "-1", Number::Uint64(u64::MAX)),
        (NumberType::Double, "0.1", Number::Double(0.1)),
    ] {
        assert_eq!(number(kind, text.as_bytes()), value, "{kind:?} {text:?}");
    }
}

// spec FTEVM-19.4: a value for a type with no value, a structure's, is not read
#[test]
fn a_structures_key_is_not_read() {
    use super::parse_value;
    use qc_types::ValueType;
    let mut host = RecordingHost::default();
    let field = FieldDef {
        slot: 40,
        kind: ValueType::Other(14),
    };
    let mut written = Vec::new();
    parse_value(&mut host, field, b"5", &mut |_, slot, _| written.push(slot)).expect("passed over");
    assert!(written.is_empty(), "{written:?}");
}
