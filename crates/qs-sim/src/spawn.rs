// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_edict.c, ED_LoadFromFile, ED_ParseEdict, ED_ParseEpair
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/common.c, COM_Parse
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/pr_edict.c, ED_ParseEdict, ED_LoadFromFile

//! Spawning a map's entities, id's `ED_LoadFromFile` (EDICT-8).
//!
//! `ED_LoadFromFile` reads the entity lump a map carries, one `{ "key" "value" ... }` entity
//! at a time, applies each pair to a field (`ED_ParseEpair`), inhibits the entities a skill
//! or deathmatch setting excludes (EDICT-8.4), and calls each surviving entity's spawn
//! function (EDICT-8.6). The tokenizer is id's `COM_Parse` (EDICT-8.8). The caller supplies
//! the engine operations through a [`SpawnHost`]: allocating edicts, finding fields and
//! functions, reading and writing fields, making engine strings, reading a setting, and
//! running or freeing an entity.
//!
//! The port keeps id's behaviour, not its C: the globals are the explicit [`SpawnHost`], the
//! errors are [`SpawnError`] values rather than `Sys_Error`/`Host_Error`, and every
//! conversion is written out. Where id's C is undefined, a vector value with fewer than three
//! components, the spec fixes the answer and this follows it (EDICT-8.3).
//!
//! Implements `docs/spec/edicts.md` EDICT-8. The edicts are [`qc_edict`]; the field type
//! conversions are PROGS-17; the string escapes are `qc_edict::ed_new_string`
//! (EXAMPLE-1), as EDICT-8.2 requires.

use crate::offsets::{FieldOffset, GlobalOffset};
use crate::protocol::EntAlpha;
use qc_builtins::fte::EntityWords;
use qc_builtins::math::q_atof;
pub use qc_builtins::music::MusicKey;
use qc_edict::EdictNumber;
use qc_edict::system::SystemDefs;
use qc_progs::{Definitions, Game};
use qc_types::{Etype, Number, NumberType, Slot, ValueType, c_int};
use qs_bytes::atof::atof;
use qs_bytes::cursor::Cursor;
use qs_bytes::integer::{strtoll, strtoull};

/// `SPAWNFLAG_NOT_EASY` (EDICT-8.4), id's `WinQuake/server.h`.
pub const EDICT_SPAWNFLAG_NOT_EASY: i32 = 256;
/// `SPAWNFLAG_NOT_MEDIUM` (EDICT-8.4), id's `WinQuake/server.h`.
pub const EDICT_SPAWNFLAG_NOT_MEDIUM: i32 = 512;
/// `SPAWNFLAG_NOT_HARD` (EDICT-8.4), id's `WinQuake/server.h`.
pub const EDICT_SPAWNFLAG_NOT_HARD: i32 = 1024;
/// `SPAWNFLAG_NOT_DEATHMATCH` (EDICT-8.4), id's `WinQuake/server.h`.
pub const EDICT_SPAWNFLAG_NOT_DEATHMATCH: i32 = 2048;

/// One token id's `COM_Parse` yields (EDICT-8.8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    /// A token: the bytes of `com_token`, a word or a quoted string's content.
    Word(Vec<u8>),
    /// End of the text (`COM_Parse` returned `NULL`).
    End,
}

/// A field a progs declares, found by name (id's `ED_FindField`, PROGS-9.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldDef {
    /// The field slot the key names (its `ofs`, the first slot of the value).
    pub slot: usize,
    /// The type its value is read as.
    pub kind: ValueType,
}

/// Why spawning a map's entities failed (EDICT-8.8, EDICT-8.2), id's `Sys_Error` or
/// `Host_Error` messages.
///
/// The three tokenizer errors are EDICT-8.8; `ParseError` is id's `ED_ParseEdict: parse error`
/// for an unknown function or field name in `ED_ParseEpair` (EDICT-8.2); `NoFreeEdicts` is
/// `ED_Alloc` with the array full (EDICT-6.2); `BadEdictNumber` is `EDICT_NUM` given an entity
/// key's number out of range (EDICT-1.7, EDICT-8.2). `ParseError` is a host error and the rest
/// are fatal (`Sys_Error`), but all of them happen while the map loads, when no shutdown runs
/// (DIFF-8.3), so the host treats them alike: one error record with function 0 and statement
/// -1 (DIFF-8.1), then the scenario ends. The classname errors of EDICT-8.5 are not errors in
/// id (the entity is freed and a message printed), so the host frees the edict and goes on; an
/// error the spawn function raises is a [`qc_vm::RunError`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpawnError {
    /// id's `ED_LoadFromFile: found <token> when expecting {` (EDICT-8.8).
    ExpectedBrace {
        /// The token found where `{` was expected.
        token: Vec<u8>,
    },
    /// FTE's `Bad entity lump: '<token>' not recognised (last ent was <n>)` (FTEBI-49.3).
    BadLump {
        /// The word found where `{` was expected.
        token: Vec<u8>,
        /// The entity before it.
        last: EdictNumber,
    },
    /// FTE's `Progs loading found <token>, not '{'` (FTEBI-49.3).
    NoBrace {
        /// The word found after an entity's number.
        token: Vec<u8>,
    },
    /// id's `ED_ParseEntity: EOF without closing brace` (EDICT-8.8).
    EofInEntity,
    /// id's `ED_ParseEntity: closing brace without data` (EDICT-8.8).
    BraceWithoutData,
    /// id's `ED_ParseEdict: parse error` (EDICT-8.2): an unknown function or field name.
    ParseError,
    /// id's `ED_Alloc: no free edicts` (EDICT-6.2): the map has more entities than the array
    /// holds.
    NoFreeEdicts,
    /// id's `EDICT_NUM: bad number <n>` (EDICT-1.7): an entity key's `atoi(value)` is negative
    /// or not less than `LIMIT_MAX_EDICTS` (EDICT-8.2).
    BadEdictNumber {
        /// The number `atoi` gave.
        number: i32,
    },
    /// QuakeWorld's `SV_FlushSignon` moved past its seventh signon buffer (QW-3.10).
    SignonBuffers,
}

impl core::fmt::Display for SpawnError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ExpectedBrace { token } => write!(
                f,
                "ED_LoadFromFile: found {} when expecting {{",
                String::from_utf8_lossy(token)
            ),
            Self::BadLump { token, last } => write!(
                f,
                "Bad entity lump: '{}' not recognised (last ent was {})",
                String::from_utf8_lossy(token),
                last.index()
            ),
            Self::NoBrace { token } => write!(
                f,
                "Progs loading found {}, not '{{'",
                String::from_utf8_lossy(token)
            ),
            Self::EofInEntity => f.write_str("ED_ParseEntity: EOF without closing brace"),
            Self::BraceWithoutData => f.write_str("ED_ParseEntity: closing brace without data"),
            Self::ParseError => f.write_str("ED_ParseEdict: parse error"),
            Self::NoFreeEdicts => f.write_str("ED_Alloc: no free edicts"),
            Self::BadEdictNumber { number } => write!(f, "EDICT_NUM: bad number {number}"),
            Self::SignonBuffers => f.write_str("sv.num_signon_buffers == MAX_SIGNON_BUFFERS-1"),
        }
    }
}

impl core::error::Error for SpawnError {}

/// A reader over the entity-lump bytes that yields id's `COM_Parse` tokens (EDICT-8.8).
///
/// Ported from `WinQuake/common.c`, `COM_Parse`: skip whitespace (every byte whose value as a
/// signed `char` is at most a space, so a byte 0x80 or above is whitespace too) and `//`
/// comments, read a quoted string up to the next `"` or the end, read a single-character
/// token for one of `{ } ) ( ' :`, or read a word up to the next byte at most a space or a
/// single-character delimiter; QuakeWorld's has no single-character tokens (QW-15.12).
#[derive(Clone, Debug)]
pub struct Parser<'a> {
    data: &'a [u8],
    pos: usize,
    /// Where the text of the entity that is being read starts.
    entity: usize,
    rules: ParseRules,
}

/// Which function splits the text into words (EDICT-8.8, QW-15.12, FTEBI-49.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParseRules {
    /// `WinQuake/common.c`'s, with the single-character tokens `{ } ) ( ' :`.
    #[default]
    Quake,
    /// `QW/client/common.c`'s, which reads a word up to white space alone.
    QuakeWorld,
    /// `QCC_COM_Parse` of `engine/qclib/qcc_cmdlib.c`, by which FTE reads a level's entities.
    Fteqw,
}

impl ParseRules {
    /// The rules of `game`'s engine.
    #[must_use]
    pub const fn of(game: qc_progs::Game) -> Self {
        match game {
            qc_progs::Game::QuakeWorld => Self::QuakeWorld,
            qc_progs::Game::Quake | qc_progs::Game::Hexen2 => Self::Quake,
        }
    }

    /// Whether `byte` is a token of its own: Quake's `{ } ) ( ' :`, and none of QuakeWorld's.
    const fn is_single(self, byte: u8) -> bool {
        match self {
            Self::Quake => matches!(byte, b'{' | b'}' | b')' | b'(' | b'\'' | b':'),
            // FTE's words are read by a tokenizer of their own.
            Self::QuakeWorld | Self::Fteqw => false,
        }
    }

    /// Why `token` may not stand where the `{` of the entity after `last` should be.
    const fn unexpected(self, token: Vec<u8>, last: EdictNumber) -> SpawnError {
        match self {
            Self::Quake | Self::QuakeWorld => SpawnError::ExpectedBrace { token },
            Self::Fteqw => SpawnError::BadLump { token, last },
        }
    }
}

/// C's `*data <= ' '` for a signed `char data`: a byte is whitespace when, read as a signed
/// `char`, it is at most a space. On the build id ships `char` is signed, so 0x80 to 0xFF are
/// negative and count as whitespace.
fn is_space(byte: u8) -> bool {
    byte.cast_signed() <= b' '.cast_signed()
}

/// C's `c > 32` for a signed `char c`: a byte continues a word when, read signed, it is above
/// 32; a byte 0x80 or above is negative, so it ends the word.
fn above_space(byte: u8) -> bool {
    byte.cast_signed() > 32
}

impl<'a> Parser<'a> {
    /// A parser over `data` under `rules`, such as the entity lump as `ED_LoadFromFile`
    /// receives it (EDICT-8.1).
    #[must_use]
    pub const fn new(data: &'a [u8], rules: ParseRules) -> Self {
        Self {
            data,
            pos: 0,
            entity: 0,
            rules,
        }
    }

    /// How far into the data the cursor is.
    pub(crate) const fn position(&self) -> usize {
        self.pos
    }

    /// The text of the entity that is being read, up to the cursor.
    pub(crate) fn entity_text(&self) -> &'a [u8] {
        self.data.get(self.entity..self.pos).unwrap_or_default()
    }

    /// The text after the cursor.
    pub(crate) fn rest(&self) -> &'a [u8] {
        self.data.get(self.pos..).unwrap_or_default()
    }

    /// Advances the cursor by `count` bytes.
    pub(crate) fn skip(&mut self, count: usize) {
        self.pos = self.pos.saturating_add(count);
    }

    /// The byte at the cursor, or `None` at the end.
    fn peek(&self) -> Option<u8> {
        self.data.get(self.pos).copied()
    }

    /// Advances the cursor by one byte.
    fn bump(&mut self) {
        self.pos = self.pos.saturating_add(1);
    }

    /// The next token, id's `COM_Parse` (EDICT-8.8). `Token::End` is id's `NULL` return.
    ///
    /// id's `*data == 0` ends the text: the entity lump has a NUL after its last byte
    /// (DIFF-2.5), which `COM_Parse` sees as end of file. This parser treats both the real end
    /// of the slice and a NUL byte as the end, since the lump's one trailing NUL is the only
    /// NUL a map's entity text holds.
    pub fn next_token(&mut self) -> Token {
        match self.rules {
            ParseRules::Quake | ParseRules::QuakeWorld => {}
            ParseRules::Fteqw => {
                let (text, at) = (self.data, self.pos);
                let mut words = Cursor { text, at };
                let word = words.next_word();
                self.pos = words.at;
                return word.map_or(Token::End, Token::Word);
            }
        }
        // COM_Parse: skip whitespace; a 0 byte is end of file.
        loop {
            match self.peek() {
                None | Some(0) => return Token::End,
                // skip // comments
                Some(b'/') if self.data.get(self.pos.saturating_add(1)) == Some(&b'/') => {
                    while let Some(c) = self.peek() {
                        if c == b'\n' {
                            break;
                        }
                        self.bump();
                    }
                }
                Some(c) if is_space(c) => self.bump(),
                Some(_) => break,
            }
        }

        let Some(c) = self.peek() else {
            return Token::End;
        };

        // handle quoted strings specially
        if c == b'"' {
            self.bump();
            let mut token = Vec::new();
            loop {
                match self.peek() {
                    // c == '"' || !c: the closing quote or a 0 byte ends the string; the quote
                    // is consumed, the 0 is not (the lump's only 0 is the trailing one).
                    None | Some(0) => return Token::Word(token),
                    Some(b'"') => {
                        self.bump();
                        return Token::Word(token);
                    }
                    Some(byte) => {
                        token.push(byte);
                        self.bump();
                    }
                }
            }
        }

        // parse single characters
        if self.rules.is_single(c) {
            self.bump();
            return Token::Word(vec![c]);
        }

        // parse a regular word: read until a byte at most a space or a single-char delimiter.
        let mut token = Vec::new();
        while let Some(byte) = self.peek() {
            token.push(byte);
            self.bump();
            match self.peek() {
                Some(next) if self.rules.is_single(next) => break,
                Some(next) if above_space(next) => {}
                _ => break,
            }
        }
        Token::Word(token)
    }

    /// Reads one entity's `{ ... }` block, applies its keys and decides whether to spawn it, id's
    /// `ED_ParseEdict` (EDICT-8.2, EDICT-8.5).
    ///
    /// The opening `{` has been read by [`load_from_file`]. `classname` is read from the pairs and
    /// its function looked up after the keys are applied, as id does.
    fn parse_edict<H: SpawnHost>(
        &mut self,
        host: &mut H,
        edict: EdictNumber,
    ) -> Result<(Parsed, Vec<u8>), SpawnError> {
        let (classname, _init) = self.parse_pairs(host, edict)?;
        // EDICT-8.5: no classname, or a classname that names no function, frees the entity.
        let Some(classname) = classname else {
            return Ok((Parsed::NoSpawn, Vec::new()));
        };
        let parsed = match host.find_function(&classname) {
            Some(function) => Parsed::Spawn(function),
            None => Parsed::NoSpawn,
        };
        Ok((parsed, classname))
    }

    /// Reads the entity whose `{` has been read into `edict`, and spawns it or frees it
    /// (EDICT-8.2, EDICT-8.4 to EDICT-8.6).
    ///
    /// # Errors
    ///
    /// As [`load_from_file`].
    pub(crate) fn load_entity<H: SpawnHost>(
        &mut self,
        host: &mut H,
        edict: EdictNumber,
        inhibit: Inhibit,
    ) -> Result<LoadedEntity, LoadError> {
        let (parsed, classname) = self.parse_edict(host, edict).map_err(LoadError::Spawn)?;
        // EDICT-8.4: remove the things a setting excludes, after the keys are applied.
        let function = match parsed {
            Parsed::Spawn(function) if !inhibit.inhibits(host.spawnflags(edict)) => function,
            Parsed::Spawn(_) | Parsed::NoSpawn => {
                host.free(edict);
                return Ok(LoadedEntity {
                    classname,
                    edict: None,
                    counted: SpawnCounts::default(),
                });
            }
        };
        // BALANCE-1.1: the counters around the spawn function.
        let before = SpawnCounts::now(host);
        host.spawn(edict, function).map_err(LoadError::Run)?;
        host.flush_signon().map_err(LoadError::Spawn)?;
        Ok(LoadedEntity {
            classname,
            edict: Some(edict),
            counted: SpawnCounts::now(host).since(before),
        })
    }

    /// `ED_ParseEdict` for a saved game's edict (PHYS-10.5): its keys applied to `edict`, after
    /// the opening `{`; whether any pair was read, id's `init`, without which the edict is free.
    ///
    /// # Errors
    ///
    /// As [`load_from_file`]'s parse errors.
    pub(crate) fn parse_saved_edict<H: SpawnHost>(
        &mut self,
        host: &mut H,
        edict: EdictNumber,
    ) -> Result<bool, SpawnError> {
        self.parse_pairs(host, edict).map(|(_, init)| init)
    }

    /// Every `"key" "value"` pair up to the closing `}`, applied to `edict`: the `classname`
    /// read, and whether any pair was, id's `init`, set once a value is read (EDICT-8.2).
    fn parse_pairs<H: SpawnHost>(
        &mut self,
        host: &mut H,
        edict: EdictNumber,
    ) -> Result<(Option<Vec<u8>>, bool), SpawnError> {
        let mut classname: Option<Vec<u8>> = None;
        let mut init = false;
        loop {
            // parse the key
            let keyname = match self.next_token() {
                Token::Word(word) if word == b"}" => break,
                Token::Word(word) => word,
                Token::End => return Err(SpawnError::EofInEntity),
            };

            // parse the value
            let value = match self.next_token() {
                Token::Word(word) if word == b"}" => return Err(SpawnError::BraceWithoutData),
                Token::Word(word) => word,
                Token::End => return Err(SpawnError::EofInEntity),
            };
            init = true;

            // Remember the classname (as the key is read, EDICT-8.2, QW-7.2) for the
            // spawn-function lookup.
            if key_as_read(host.game(), &keyname) == b"classname" {
                classname = Some(qc_edict::ed_new_string(&value));
            }

            apply_key(host, edict, &keyname, &value)?;
        }
        Ok((classname, init))
    }
}

/// The engine operations `ED_LoadFromFile`, `ED_ParseEdict` and `ED_ParseEpair` need
/// (EDICT-8), supplied by the host so the port stays pure.
///
/// Each method is one piece of id's code: allocating an edict (`ED_Alloc`, EDICT-6, and the
/// world for the first entity, EDICT-4.2); finding a field or function by name
/// (`ED_FindField`, `ED_FindFunction`); reading a global (for the `field` key type, which
/// reads `G_INT(def->ofs)`); writing an edict field; making an engine string; reading the
/// `spawnflags` field for the inhibition test; and running the spawn function or freeing the
/// entity. The spawn function runs through `self`, which the host sets to the entity
/// (EDICT-8.6).
pub trait SpawnHost {
    /// Allocates the edict for the next entity at `place` (EDICT-8.2): the map's first entity
    /// goes into edict 0 without clearing it (EDICT-4.2); a later one comes from `ED_Alloc`
    /// (EDICT-6), which clears it. Returns the edict number.
    ///
    /// # Errors
    ///
    /// [`SpawnError::NoFreeEdicts`], id's fatal `ED_Alloc: no free edicts` (EDICT-6.2), when
    /// the array is full.
    fn allocate(&mut self, place: EdictPlace) -> Result<EdictNumber, SpawnError>;

    /// The entity value of edict `number`, id's `EDICT_TO_PROG(EDICT_NUM(number))`, for an
    /// entity key (EDICT-8.2, EDICT-1.5).
    ///
    /// # Errors
    ///
    /// [`SpawnError::BadEdictNumber`], id's fatal `EDICT_NUM: bad number <n>` (EDICT-1.7), when
    /// `number` is negative or not less than `LIMIT_MAX_EDICTS`.
    fn edict_value(&self, number: i32) -> Result<i32, SpawnError>;

    /// The field named `name`, id's `ED_FindField`. `None` when the progs does not declare it
    /// (EDICT-8.2: the key is then ignored).
    fn find_field(&self, name: &[u8]) -> Option<FieldDef>;

    /// The function index named `name`, id's `ED_FindFunction`. `None` when no function has the
    /// name (EDICT-8.2: `ED_ParseEdict: parse error`; EDICT-8.5: no spawn function).
    fn find_function(&self, name: &[u8]) -> Option<i32>;

    /// The global at slot `slot`, for the `field` key type (EDICT-8.2). `None` out of range.
    fn global(&self, slot: GlobalOffset) -> Option<Slot>;

    /// The system definitions the progs spawning the entities was compiled against (QW-1.2,
    /// H2-1.1).
    fn definitions(&self) -> Definitions;

    /// The game whose progs spawns the entities (QW-1), which decides how keys are read
    /// (QW-7.2).
    fn game(&self) -> Game {
        self.definitions().game()
    }

    /// The system definitions of the progs' game, where its system globals are (QW-1.5).
    fn defs(&self) -> SystemDefs {
        SystemDefs::of(self.definitions())
    }

    /// How the level's text is split into words.
    fn parse_rules(&self) -> ParseRules {
        ParseRules::of(self.game())
    }

    /// Reads the next entity of the level into `edict` and has it enter the level. `parser` has
    /// read its `{`.
    ///
    /// # Errors
    ///
    /// As [`load_from_file`].
    fn load_entity(
        &mut self,
        parser: &mut Parser<'_>,
        edict: EdictNumber,
        inhibit: Inhibit,
    ) -> Result<LoadedEntity, LoadError>
    where
        Self: Sized,
    {
        parser.load_entity(self, edict, inhibit)
    }

    /// Writes field slot `field` of edict `edict` (EDICT-8.2).
    fn set_field(&mut self, edict: EdictNumber, field: FieldOffset, value: Slot);

    /// Makes an engine string holding `text` and returns its value (EDICT-13.1).
    fn make_string(&mut self, text: Vec<u8>) -> i32;

    /// The `spawnflags` field of edict `edict`, read for the inhibition test (EDICT-8.4).
    fn spawnflags(&self, edict: EdictNumber) -> f32;

    /// Spawns edict `edict` by calling function `function` with `self` set to it (EDICT-8.6).
    ///
    /// # Errors
    ///
    /// Whatever the spawn function raises (DIFF-8.1).
    fn spawn(&mut self, edict: EdictNumber, function: i32) -> Result<(), qc_vm::RunError>;

    /// After a spawn function of the map: QuakeWorld's `SV_FlushSignon` (QW-3.10), which
    /// moves on to a new signon buffer once the last is near full; Quake has no such step.
    ///
    /// # Errors
    ///
    /// [`SpawnError::SignonBuffers`] when QuakeWorld's eight are in use.
    fn flush_signon(&mut self) -> Result<(), SpawnError>;

    /// Frees edict `edict`, id's `ED_Free` (EDICT-7), for an inhibited or classless entity
    /// (EDICT-8.4, EDICT-8.5).
    fn free(&mut self, edict: EdictNumber);

    /// QuakeSpasm's "hack to support .alpha even when progs.dat doesn't know about it": an
    /// `alpha` key sets the edict's `ent->alpha` beside its fields (NET-6.8). A host with no
    /// alpha ignores it.
    fn set_alpha(&mut self, edict: EdictNumber, alpha: EntAlpha) {
        let _ = (edict, alpha);
    }

    /// Hexen II's music key `key` with the value `value`, read into `sv`'s music in place of
    /// any field (H2-13.4). A host with no music ignores it.
    fn set_music(&mut self, key: MusicKey, value: &[u8]) {
        let _ = (key, value);
    }
}

/// Hexen II's music, `sv.midi_name` and `sv.cd_track`, which the `MIDI` and `CD` keys of any
/// of the map's entities set (H2-13.4); empty and 0 until one does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Music {
    midi_name: Vec<u8>,
    cd_track: u8,
}

impl Music {
    /// `sizeof(sv.midi_name)`, which `q_strlcpy` keeps the name and its terminator within.
    const MIDI_NAME_SIZE: usize = 128;

    /// Key `key`'s value `value` read in (H2-13.4): `q_strlcpy` keeps the first 127 bytes of
    /// a MIDI name; a CD track is `(byte)atoi(value)`, the low byte of C's `atoi`.
    pub fn set(&mut self, key: MusicKey, value: &[u8]) {
        match key {
            MusicKey::Midi => {
                let kept = Self::MIDI_NAME_SIZE.saturating_sub(1);
                let name = c_string(value);
                self.midi_name = name.get(..kept).unwrap_or(name).to_vec();
            }
            MusicKey::Cd => {
                let [low, ..] = c_atoi(value).to_le_bytes();
                self.cd_track = low;
            }
        }
    }

    /// `sv.midi_name`.
    #[must_use]
    pub fn midi_name(&self) -> &[u8] {
        &self.midi_name
    }

    /// `sv.cd_track`.
    #[must_use]
    pub fn cd_track(&self) -> u8 {
        self.cd_track
    }
}

/// Converts one `"key" "value"` pair's value by the field's type and writes it, id's
/// `ED_ParseEpair` (EDICT-8.2).
///
/// # Errors
///
/// [`SpawnError::ParseError`] for an unknown function or field name;
/// [`SpawnError::BadEdictNumber`] for an entity number out of range.
fn parse_epair<H: SpawnHost>(
    host: &mut H,
    edict: EdictNumber,
    field: FieldDef,
    value: &[u8],
) -> Result<(), SpawnError> {
    parse_value(host, field, value, &mut |host, slot, value| {
        host.set_field(edict, FieldOffset::new(slot), value);
    })
}

/// `ED_ParseEpair` into any base: `value` converted by `field`'s type and written through
/// `write`, which takes the slot from the base, `&ent->v` for an entity's key or
/// `pr_globals` for `ED_ParseGlobals` (EDICT-8.2, PHYS-10.5).
///
/// # Errors
///
/// As [`parse_epair`].
pub(crate) fn parse_value<H: SpawnHost>(
    host: &mut H,
    field: FieldDef,
    value: &[u8],
    write: &mut dyn FnMut(&mut H, usize, Slot),
) -> Result<(), SpawnError> {
    let etype = match field.kind {
        ValueType::Id(etype) => etype,
        ValueType::Number(kind) => {
            for (at, half) in (field.slot..).zip(number(kind, value).slots()) {
                write(host, at, half);
            }
            return Ok(());
        }
        // id's `default: break;` and FTE's `default: return false;` write nothing.
        ValueType::Other(_) => return Ok(()),
    };
    match etype {
        // ev_string: ED_NewString's escapes, a new engine string (EDICT-8.2, EXAMPLE-1).
        Etype::String => {
            let decoded = qc_edict::ed_new_string(value);
            let string = host.make_string(decoded);
            write(host, field.slot, Slot::from_i32(string));
        }
        // ev_float: C atof (EDICT-8.2).
        Etype::Float => write(host, field.slot, Slot::from_f32(c_atof(value))),
        // ev_vector: three atof values, a missing component 0 (EDICT-8.3).
        Etype::Vector => {
            let [x, y, z] = parse_vector(value);
            write(host, field.slot, Slot::from_f32(x));
            write(host, field.slot.saturating_add(1), Slot::from_f32(y));
            write(host, field.slot.saturating_add(2), Slot::from_f32(z));
        }
        // ev_entity: id stores EDICT_TO_PROG(EDICT_NUM(atoi(s))), the entity value of edict
        // atoi(value) (EDICT-8.2, EDICT-1.5); EDICT_NUM fails fatally on a number out of range
        // (EDICT-1.7).
        Etype::Entity => {
            let entity = host.edict_value(c_atoi(value))?;
            write(host, field.slot, Slot::from_i32(entity));
        }
        // ev_function: the function of that name (EDICT-8.2); unknown is a parse error.
        Etype::Function => {
            let name = c_string(value);
            let function = host.find_function(name).ok_or(SpawnError::ParseError)?;
            write(host, field.slot, Slot::from_i32(function));
        }
        // ev_field: the value of the global whose slot is the named field's offset: id reads
        // G_INT(ED_FindField(s)->ofs) (EDICT-8.2); an unknown field name is a parse error.
        Etype::Field => {
            let name = c_string(value);
            let named = host.find_field(name).ok_or(SpawnError::ParseError)?;
            let global = host
                .global(GlobalOffset::new(named.slot))
                .unwrap_or(Slot::ZERO);
            write(host, field.slot, global);
        }
        // ev_void and ev_pointer are never a field's declared type a map key names.
        Etype::Void | Etype::Pointer => {}
    }
    Ok(())
}

/// The number of type `kind` that `text` says, as FTE's `ED_ParseEval` reads it (FTEVM-19.2).
fn number(kind: NumberType, text: &[u8]) -> Number {
    match kind {
        NumberType::Integer => Number::Integer(c_int(strtoll(text).0)),
        NumberType::Uint => Number::Uint(c_int(strtoull(text).0.cast_signed()).cast_unsigned()),
        NumberType::Int64 => Number::Int64(strtoll(text).0),
        NumberType::Uint64 => Number::Uint64(strtoull(text).0),
        NumberType::Double => Number::Double(atof(c_string(text))),
    }
}

/// Applies one `"key" "value"` pair, with the key fix-ups of EDICT-8.2 before the type
/// conversion: the `angle`/`light` renames, the trailing-space trim, the `_` skip and the
/// unknown-field skip.
pub(crate) fn apply_key<H: SpawnHost>(
    host: &mut H,
    edict: EdictNumber,
    key: &[u8],
    value: &[u8],
) -> Result<(), SpawnError> {
    let key = key_as_read(host.game(), key);

    // "angle" -> "angles", value v -> "0 v 0"; "light" -> "light_lev".
    let rewritten: Option<Vec<u8>>;
    let (key, value): (&[u8], &[u8]) = if key == b"angle" {
        let mut v = Vec::with_capacity(value.len().saturating_add(4));
        v.extend_from_slice(b"0 ");
        v.extend_from_slice(value);
        v.extend_from_slice(b" 0");
        rewritten = Some(v);
        (b"angles", rewritten.as_deref().unwrap_or(value))
    } else if key == b"light" {
        (b"light_lev", value)
    } else {
        (key, value)
    };

    // A key starting with `_` is ignored (EDICT-8.2).
    if key.first() == Some(&b'_') {
        return Ok(());
    }

    // H2-13.4: "MIDI" and "CD", in any case, set the music and are not fields.
    match host.game() {
        Game::Hexen2 => {
            if let Some(music) = MusicKey::named(key) {
                host.set_music(music, value);
                return Ok(());
            }
        }
        Game::Quake | Game::QuakeWorld => {}
    }

    // NET-6.8: `ent->alpha = ENTALPHA_ENCODE(Q_atof(com_token))`, whether or not a field
    // follows.
    if key == b"alpha" {
        let text = String::from_utf8_lossy(value);
        host.set_alpha(edict, EntAlpha::encode(q_atof(&text)));
    }

    // A key that names no field is ignored, with the message `'<key>' is not a field`
    // (EDICT-8.2); the message is console output and not compared (DIFF-3.5).
    let Some(field) = host.find_field(key) else {
        return Ok(());
    };

    parse_epair(host, edict, field, value)
}

/// What [`parse_edict`] decided about one entity (EDICT-8.5, EDICT-8.6).
enum Parsed {
    /// Spawn the entity: call the function its `classname` names (EDICT-8.6).
    Spawn(i32),
    /// Free the entity instead (EDICT-8.5): no `classname`, or a `classname` naming no
    /// function.
    NoSpawn,
}

/// One entity of the lump as [`load_from_file`] left it.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadedEntity {
    /// Its `classname`, empty for none.
    pub classname: Vec<u8>,
    /// The edict its spawn function ran on, `None` for one inhibited or classless.
    pub edict: Option<EdictNumber>,
    /// What its spawn function added to the game's counters; nothing for one not spawned.
    pub counted: SpawnCounts,
}

/// What one spawn function added to the program's counters of the level, the system globals
/// `total_monsters` and `total_secrets` (EDICT-11.8): each read before the function ran and
/// after it (BALANCE-1.1). Not id's: the engine never reads them while it spawns.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpawnCounts {
    /// The change in `total_monsters`.
    pub monsters: f32,
    /// The change in `total_secrets`.
    pub secrets: f32,
}

impl SpawnCounts {
    /// The counters as `host` holds them now, 0 for one it cannot read.
    pub(crate) fn now<H: SpawnHost>(host: &H) -> Self {
        let read = |name: &str| {
            host.defs()
                .global_by_name(name)
                .and_then(|var| host.global(GlobalOffset::new(var.slot)))
                .map_or(0.0, Slot::as_f32)
        };
        Self {
            monsters: read("total_monsters"),
            secrets: read("total_secrets"),
        }
    }

    /// What was added from `before` to `self`.
    pub(crate) fn since(self, before: Self) -> Self {
        Self {
            monsters: self.monsters - before.monsters,
            secrets: self.secrets - before.secrets,
        }
    }
}

/// `key` as `ED_ParseEdict` reads it in `game`: with its trailing spaces removed in Quake's
/// (EDICT-8.2), as it is in QuakeWorld's, which has no such trim (QW-7.2).
fn key_as_read(game: Game, key: &[u8]) -> &[u8] {
    match game {
        Game::Quake | Game::Hexen2 => trim_trailing_spaces(key),
        Game::QuakeWorld => key,
    }
}

/// `key` with its trailing spaces removed (EDICT-8.2).
fn trim_trailing_spaces(key: &[u8]) -> &[u8] {
    let mut key = key;
    while let Some((&b' ', head)) = key.split_last() {
        key = head;
    }
    key
}

/// Whether the `deathmatch` setting is on, which inhibits other entities than the skill
/// settings do (EDICT-8.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deathmatch {
    /// `deathmatch` is not 0.
    On,
    /// `deathmatch` is 0.
    Off,
}

impl Deathmatch {
    /// The `deathmatch` setting's value read as on when it is not 0 (EDICT-8.4).
    #[must_use]
    pub fn from_setting(value: f32) -> Self {
        if value == 0.0 { Self::Off } else { Self::On }
    }
}

/// Where [`SpawnHost::allocate`] puts the next entity (EDICT-8.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdictPlace {
    /// The map's first entity: edict 0, not cleared (EDICT-4.2).
    World,
    /// A later one: `ED_Alloc`, which clears it (EDICT-6).
    Allocated,
}

/// Which entities `ED_LoadFromFile` frees before their spawn functions run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inhibit {
    /// Quake's, by the deathmatch and skill settings (EDICT-8.4): `deathmatch` is the setting,
    /// `skill` `(int)(skill + 0.5)` clamped to 0 to 3 (DIFF-3.2).
    Quake {
        /// The `deathmatch` setting.
        deathmatch: Deathmatch,
        /// The skill.
        skill: i32,
    },
    /// QuakeWorld's, every entity flagged not in deathmatch whatever the settings, and none by
    /// skill (QW-7.2).
    QuakeWorld,
    /// Hexen II's, by the game played and the skill, with its own flags (H2-13.8): `skill`
    /// `skill.integer` clamped to 0 to 4.
    Hexen2 {
        /// Deathmatch, cooperative or single player, and in single player the class.
        play: Hexen2Play,
        /// The skill.
        skill: i32,
    },
}

/// The game Hexen II's `ED_LoadFromFile` inhibits entities for (H2-13.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hexen2Play {
    /// `deathmatch.integer` is not 0.
    Deathmatch,
    /// `coop.integer` is not 0, and `deathmatch.integer` is.
    Coop,
    /// Neither: single player, as the local client's `_cl_playerclass` plays.
    Single(PlayerClass),
}

/// A Hexen II player class, `cl_playerclass.integer` (H2-13.8): 1 Paladin, 2 Crusader, 3
/// Necromancer, 4 Assassin, 5 Demoness; any other number is no class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerClass(i32);

/// `CLASS_PALADIN`.
const CLASS_PALADIN: i32 = 1;
/// `CLASS_CLERIC`, the Crusader.
const CLASS_CLERIC: i32 = 2;
/// `CLASS_NECROMANCER`.
const CLASS_NECROMANCER: i32 = 3;
/// `CLASS_THEIF`, the Assassin.
const CLASS_THEIF: i32 = 4;
/// `CLASS_DEMON`, the mission pack's Demoness.
const CLASS_DEMON: i32 = 5;

/// Hexen II's `SPAWNFLAG_NOT_PALADIN` (`hexen2/server.h`).
pub const H2_SPAWNFLAG_NOT_PALADIN: i32 = 0x100;
/// Hexen II's `SPAWNFLAG_NOT_CLERIC`.
pub const H2_SPAWNFLAG_NOT_CLERIC: i32 = 0x200;
/// Hexen II's `SPAWNFLAG_NOT_NECROMANCER`, which the Demoness reads too.
pub const H2_SPAWNFLAG_NOT_NECROMANCER: i32 = 0x400;
/// Hexen II's `SPAWNFLAG_NOT_THEIF`.
pub const H2_SPAWNFLAG_NOT_THEIF: i32 = 0x800;
/// Hexen II's `SPAWNFLAG_NOT_EASY`.
pub const H2_SPAWNFLAG_NOT_EASY: i32 = 0x1000;
/// Hexen II's `SPAWNFLAG_NOT_MEDIUM`.
pub const H2_SPAWNFLAG_NOT_MEDIUM: i32 = 0x2000;
/// Hexen II's `SPAWNFLAG_NOT_HARD`.
pub const H2_SPAWNFLAG_NOT_HARD: i32 = 0x4000;
/// Hexen II's `SPAWNFLAG_NOT_DEATHMATCH`.
pub const H2_SPAWNFLAG_NOT_DEATHMATCH: i32 = 0x8000;
/// Hexen II's `SPAWNFLAG_NOT_COOP`.
pub const H2_SPAWNFLAG_NOT_COOP: i32 = 0x10000;
/// Hexen II's `SPAWNFLAG_NOT_SINGLE`.
pub const H2_SPAWNFLAG_NOT_SINGLE: i32 = 0x20000;

/// The original game's four classes in the turn the preview host gives them out (H2-29.2).
const IN_TURN: [PlayerClass; 4] = [
    PlayerClass::PALADIN,
    PlayerClass::CRUSADER,
    PlayerClass::NECROMANCER,
    PlayerClass::ASSASSIN,
];

impl PlayerClass {
    /// The Paladin, 1.
    pub const PALADIN: Self = Self(CLASS_PALADIN);
    /// The Crusader, 2.
    pub const CRUSADER: Self = Self(CLASS_CLERIC);
    /// The Necromancer, 3.
    pub const NECROMANCER: Self = Self(CLASS_NECROMANCER);
    /// The Assassin, 4.
    pub const ASSASSIN: Self = Self(CLASS_THEIF);

    /// The class `cl_playerclass.integer` names.
    #[must_use]
    pub const fn new(number: i32) -> Self {
        Self(number)
    }

    /// Its number, as `playerclass %i` sends it.
    #[must_use]
    pub const fn number(self) -> i32 {
        self.0
    }

    /// The class `places` after this one in turn, Paladin, Crusader, Necromancer, Assassin and
    /// the Paladin again (H2-29.2): a number that is none of the four, the Demoness's among
    /// them, counts as the Paladin.
    #[must_use]
    pub fn in_turn(self, places: usize) -> Self {
        let at = IN_TURN.iter().position(|&class| class == self).unwrap_or(0);
        let next = at
            .wrapping_add(places)
            .checked_rem(IN_TURN.len())
            .unwrap_or(0);
        IN_TURN.get(next).copied().unwrap_or(Self::PALADIN)
    }

    /// The flag that keeps an entity from this class's single player game, as the `switch`
    /// reads it: the Demoness's is the Necromancer's, and a number that is no class has none.
    const fn excluding_flag(self) -> i32 {
        match self.0 {
            CLASS_PALADIN => H2_SPAWNFLAG_NOT_PALADIN,
            CLASS_CLERIC => H2_SPAWNFLAG_NOT_CLERIC,
            CLASS_NECROMANCER | CLASS_DEMON => H2_SPAWNFLAG_NOT_NECROMANCER,
            CLASS_THEIF => H2_SPAWNFLAG_NOT_THEIF,
            _ => 0,
        }
    }
}

/// Hexen II's highest skill, `if (current_skill > 4)` (H2-13.8).
const H2_SKILL_MAX: i32 = 4;

/// The skill Hexen II's `SV_SpawnServer` gives a `skill` setting of `value` (H2-13.8):
/// `skill.integer`, the value truncated, clamped to 0 to 4.
#[must_use]
pub fn hexen2_skill(value: f32) -> i32 {
    ftoi(value).clamp(SKILL_EASY, H2_SKILL_MAX)
}

impl Inhibit {
    /// Hexen II's test of `flags` (H2-13.8): the game played's flag, and in single player
    /// `SPAWNFLAG_NOT_SINGLE` and the class's; then the skill's, `SV_CURSKILL >= 2` reading
    /// `SPAWNFLAG_NOT_HARD`.
    const fn hexen2_inhibits(play: Hexen2Play, skill: i32, flags: i32) -> bool {
        let by_play = match play {
            Hexen2Play::Deathmatch => H2_SPAWNFLAG_NOT_DEATHMATCH,
            Hexen2Play::Coop => H2_SPAWNFLAG_NOT_COOP,
            Hexen2Play::Single(class) => H2_SPAWNFLAG_NOT_SINGLE | class.excluding_flag(),
        };
        if flags & by_play != 0 {
            return true;
        }
        let by_skill = match skill {
            SKILL_EASY => H2_SPAWNFLAG_NOT_EASY,
            1 => H2_SPAWNFLAG_NOT_MEDIUM,
            _ => H2_SPAWNFLAG_NOT_HARD,
        };
        flags & by_skill != 0
    }

    /// Whether an entity with `spawnflags`, truncated to an integer for the test, is freed
    /// (EDICT-8.4, QW-7.2).
    #[must_use]
    pub fn inhibits(self, spawnflags: f32) -> bool {
        let flags = ftoi(spawnflags);
        let (deathmatch, skill) = match self {
            Self::Quake { deathmatch, skill } => (deathmatch, skill),
            Self::QuakeWorld => return flags & EDICT_SPAWNFLAG_NOT_DEATHMATCH != 0,
            Self::Hexen2 { play, skill } => return Self::hexen2_inhibits(play, skill, flags),
        };
        if deathmatch == Deathmatch::On {
            return flags & EDICT_SPAWNFLAG_NOT_DEATHMATCH != 0;
        }
        match skill {
            0 => flags & EDICT_SPAWNFLAG_NOT_EASY != 0,
            1 => flags & EDICT_SPAWNFLAG_NOT_MEDIUM != 0,
            // 2 or more: NOT_HARD. The clamp keeps skill at most 3 (DIFF-3.2).
            _ => flags & EDICT_SPAWNFLAG_NOT_HARD != 0,
        }
    }
}

/// Reads the whole entity lump and spawns each entity, id's `ED_LoadFromFile` (EDICT-8.1,
/// EDICT-8.2, EDICT-8.4 to EDICT-8.6).
///
/// `inhibit` is the inhibition test's rule and settings (DIFF-3.5, QW-7.2). The host
/// allocates each edict, applies the keys, and the entity is inhibited (EDICT-8.4) or its
/// spawn function is called (EDICT-8.6); a classless entity is freed (EDICT-8.5). The clock
/// stays at 1 throughout (EDICT-8.1), so an inhibited or classless entity is reused by the
/// next allocation (EDICT-8.7).
///
/// # Errors
///
/// [`LoadError::Spawn`] on a tokenizer or parse error (EDICT-8.8, EDICT-8.2), a full edict
/// array (EDICT-6.2) or an entity number out of range (EDICT-1.7);
/// [`LoadError::Run`] when a spawn function raises a runtime error (DIFF-8.1). Nothing after
/// the error runs.
///
/// Returns each entity of the lump in order, its classname, the edict its spawn function ran on
/// and what it added to the level's counters (BALANCE-1.1); the spawn function may have freed
/// it since, and a later entity reused it, which the host tells by the edicts in use.
pub fn load_from_file<H: SpawnHost>(
    host: &mut H,
    data: &[u8],
    inhibit: Inhibit,
) -> Result<Vec<LoadedEntity>, LoadError> {
    let rules = host.parse_rules();
    let mut parser = Parser::new(data, rules);
    let mut place = EdictPlace::World;
    let mut last = EdictNumber::WORLD;
    let mut spawned = Vec::new();
    loop {
        parser.entity = parser.pos;
        // parse the opening brace
        match (parser.next_token(), rules) {
            (Token::End, _) => break,
            (Token::Word(word), _) if word == b"{" => {}
            // FTEBI-49.3: a saved level's version, which says nothing of its entities.
            (Token::Word(word), ParseRules::Fteqw) if word == b"Version" => {
                let _version = parser.next_token();
                continue;
            }
            // FTEBI-49.3: an entity as a saved level has it, which is never the world.
            (Token::Word(word), ParseRules::Fteqw) if word == b"entity" => {
                let _number = parser.next_token();
                parser.entity = parser.pos;
                place = EdictPlace::Allocated;
                match parser.next_token() {
                    Token::Word(word) if word.first() == Some(&b'{') => {}
                    Token::Word(token) => {
                        return Err(LoadError::Spawn(SpawnError::NoBrace { token }));
                    }
                    Token::End => {
                        let token = Vec::new();
                        return Err(LoadError::Spawn(SpawnError::NoBrace { token }));
                    }
                }
            }
            (Token::Word(word), _) => return Err(LoadError::Spawn(rules.unexpected(word, last))),
        }

        // The first entity goes into edict 0 (EDICT-4.2); each later one from allocation.
        last = host.allocate(place).map_err(LoadError::Spawn)?;
        place = EdictPlace::Allocated;
        spawned.push(host.load_entity(&mut parser, last, inhibit)?);
    }
    Ok(spawned)
}

/// Either a spawn-time parse error (EDICT-8) or an error a spawn function raised (a
/// [`qc_vm::RunError`]); [`load_from_file`] threads both out of the loop.
#[derive(Debug)]
pub enum LoadError {
    /// A tokenizer or parse error (EDICT-8.8, EDICT-8.2), a full edict array (EDICT-6.2) or
    /// an entity number out of range (EDICT-1.7).
    Spawn(SpawnError),
    /// An error a spawn function raised (DIFF-8.1).
    Run(qc_vm::RunError),
}

impl core::fmt::Display for LoadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Spawn(error) => error.fmt(f),
            Self::Run(error) => error.fmt(f),
        }
    }
}

impl core::error::Error for LoadError {}

/// C `atoi` of `text`: leading whitespace, an optional sign and a run of digits, stopping at
/// the first non-digit (EDICT-8.2). No digits is 0.
#[must_use]
pub fn c_atoi(text: &[u8]) -> i32 {
    let text = c_string(text);
    let mut rest = skip_c_whitespace(text);
    let negative = match rest.split_first() {
        Some((&b'-', tail)) => {
            rest = tail;
            true
        }
        Some((&b'+', tail)) => {
            rest = tail;
            false
        }
        _ => false,
    };
    let mut value: i64 = 0;
    let mut any = false;
    for &b in rest {
        if b.is_ascii_digit() {
            any = true;
            value = value
                .saturating_mul(10)
                .saturating_add(i64::from(b.wrapping_sub(b'0')));
        } else {
            break;
        }
    }
    if !any {
        return 0;
    }
    let value = if negative {
        0_i64.saturating_sub(value)
    } else {
        value
    };
    // atoi wraps to int; a map's entity numbers are small, so a saturating clamp keeps id's
    // answer for every value a map gives and never panics on a hand-built lump.
    i32::try_from(value).unwrap_or(if value < 0 { i32::MIN } else { i32::MAX })
}

/// C `atof` of `text`, rounded to an `f32`, as id's `ED_ParseEpair` converts a float value
/// (EDICT-8.2): leading whitespace, an optional sign, digits with at most one `.`, and an
/// optional decimal exponent; conversion stops at anything else. No digits is 0.
#[must_use]
pub fn c_atof(text: &[u8]) -> f32 {
    let text = c_string(text);
    let rest = skip_c_whitespace(text);
    let mut decimal = String::new();
    let mut iter = rest.iter().copied().peekable();
    if let Some(&sign) = iter.peek()
        && (sign == b'+' || sign == b'-')
    {
        if sign == b'-' {
            decimal.push('-');
        }
        iter.next();
    }
    let mut digits = false;
    let mut seen_dot = false;
    while let Some(&b) = iter.peek() {
        if b.is_ascii_digit() {
            digits = true;
            decimal.push(char::from(b));
            iter.next();
        } else if b == b'.' && !seen_dot {
            seen_dot = true;
            decimal.push('.');
            iter.next();
        } else {
            break;
        }
    }
    if digits
        && let Some(&b) = iter.peek()
        && (b == b'e' || b == b'E')
    {
        let mut exponent = String::from("e");
        iter.next();
        if let Some(&sign) = iter.peek()
            && (sign == b'+' || sign == b'-')
        {
            exponent.push(char::from(sign));
            iter.next();
        }
        let mut exp_digits = false;
        while let Some(&b) = iter.peek() {
            if b.is_ascii_digit() {
                exp_digits = true;
                exponent.push(char::from(b));
                iter.next();
            } else {
                break;
            }
        }
        if exp_digits {
            decimal.push_str(&exponent);
        }
    }
    if !digits {
        return 0.0;
    }
    let value = decimal.parse::<f64>().unwrap_or(0.0);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "spec EDICT-8.2: C atof's double is rounded to the field's f32"
    )]
    let rounded = value as f32;
    rounded
}

/// Three `atof` values separated by single spaces; a missing component is 0 (EDICT-8.3).
fn parse_vector(value: &[u8]) -> [f32; 3] {
    let text = c_string(value);
    let mut out = [0.0_f32; 3];
    for (slot, part) in out.iter_mut().zip(text.split(|&b| b == b' ')) {
        *slot = c_atof(part);
    }
    out
}

/// `text` with leading C whitespace removed (the bytes `atoi`/`atof` skip).
fn skip_c_whitespace(text: &[u8]) -> &[u8] {
    let mut rest = text;
    while let Some((&b, tail)) = rest.split_first() {
        if qs_bytes::is_c_space(b) {
            rest = tail;
        } else {
            break;
        }
    }
    rest
}

/// `text` up to its first NUL, as a C string argument would be.
fn c_string(text: &[u8]) -> &[u8] {
    text.split(|&b| b == 0).next().unwrap_or_default()
}

/// The skill DIFF-3.2 gives a `skill` setting of `value`: `(int)(skill + 0.5)` clamped to 0 to
/// 3, the value EDICT-8.4's test reads.
#[must_use]
pub fn clamp_skill(value: f32) -> i32 {
    ftoi(value + SKILL_ROUNDING).clamp(SKILL_EASY, SKILL_NIGHTMARE)
}

/// What the skill setting is rounded by before it is truncated, `skill + 0.5` (DIFF-3.2).
const SKILL_ROUNDING: f32 = 0.5;

/// The lowest skill, easy.
const SKILL_EASY: i32 = 0;
/// The highest skill, nightmare.
const SKILL_NIGHTMARE: i32 = 3;

/// C's float-to-integer conversion id's `(int)` gives on x86, as BUILTIN-2.2 fixes it:
/// truncation toward zero, and `i32::MIN` for a NaN or a value outside the `i32` range.
pub fn ftoi(value: f32) -> i32 {
    let d = f64::from(value);
    if d.is_nan() || d >= 2_147_483_648.0 || d <= -2_147_483_649.0 {
        return i32::MIN;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "spec BUILTIN-2.2: truncation toward zero, range checked above"
    )]
    let truncated = d as i32;
    truncated
}

#[cfg(test)]
mod tests;
