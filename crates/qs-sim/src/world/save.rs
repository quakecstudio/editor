// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/host_cmd.c, Host_SavegameComment, Host_Savegame_f, Host_Loadgame_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_edict.c, PR_UglyValueString, ED_Write, ED_WriteGlobals, ED_ParseGlobals

//! Saved games, as `Host_Savegame_f` writes them and `Host_Loadgame_f` reads them back
//! (PHYS-10.5): the header, the light styles, the globals the progs marks to save and every
//! edict's fields that are not zero.

use crate::offsets::FieldOffset;
use qc_builtins::EdictPrinter;
use qc_builtins::hexen2_effects::EffectsFileError;
use qc_edict::EdictNumber;
use qc_progs::{Game, Progs};
use qc_types::{EntityRef, Etype, Number, Slot, ValueType};

use qc_vm::{InProgram, ProgramNumber, ServerState};
use qs_bytes::stdio::format_f;

use super::{SpawnWatch, Spawner, World};
use crate::clients::{ClientId, NUM_SPAWN_PARMS};
use crate::messages::split_saved;
use crate::protocol::EntAlpha;
use crate::spawn::{FieldDef, ParseRules, Parser, SpawnError, Token, c_atof, parse_value};

/// `SAVEGAME_VERSION` (`host_cmd.c`).
pub const SAVEGAME_VERSION: i32 = 5;
/// `SAVEGAME_COMMENT_LENGTH` (`quakedef.h`): the comment's characters.
const SAVEGAME_COMMENT_LENGTH: usize = 39;
/// Where the comment's `kills:` count starts, `text+22`.
const SAVEGAME_KILLS_AT: usize = 22;
/// "this silliness is so we can load 1.06 save files, which have float skill values": what
/// is added before the skill is truncated (`Host_Loadgame_f`).
const SAVED_SKILL_NUDGE: f32 = 0.1;
/// `MAX_LIGHTSTYLES` (`quakedef.h`).
pub(super) const MAX_LIGHTSTYLES: usize = 64;
/// `char str[32768]`: the most bytes `Host_Loadgame_f` reads for one `{ ... }` block, its
/// terminator included.
const SAVEGAME_BLOCK: usize = 32768;

/// A saved game's text as `Host_Loadgame_f` reads its header (PHYS-10.5).
#[derive(Clone, Debug, PartialEq)]
pub struct SaveGame {
    /// The comment, the level's name and kills, spaces written as `_`.
    pub comment: Vec<u8>,
    /// The client's spawn parms.
    pub parms: [f32; NUM_SPAWN_PARMS],
    /// `current_skill`, `(int)(tfloat + 0.1)` of the stored float.
    pub skill: i32,
    /// The map to spawn before the edicts are read back.
    pub map: String,
    /// `sv.time`.
    pub time: f32,
    lightstyles: Vec<Vec<u8>>,
    /// The globals' and the edicts' blocks.
    blocks: Vec<u8>,
}

/// Why a saved game could not be written or read (PHYS-10.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveError {
    /// "Not playing a local game.": no player has entered the game.
    NotPlaying,
    /// "Can't save multiplayer games.": the world has more than one client slot.
    Multiplayer,
    /// The program has added others, whose globals the file has no place for (FTEVM-24.11).
    Added,
    /// "Can't savegame with a dead player".
    DeadPlayer,
    /// "Savegame is version `<n>`, not 5".
    Version(i32),
    /// The file ends before its header does.
    Truncated,
    /// "Loadgame buffer overflow": a block of 32767 bytes or more before its `}`.
    BlockOverflow,
    /// "First token isn't a brace".
    NoBrace,
    /// More edicts than the world holds (`EDICT_NUM: bad number`).
    TooManyEdicts,
    /// A block's pairs do not parse (`ED_ParseEntity`, `ED_ParseEdict: parse error`).
    Parse(SpawnError),
    /// A value that names nothing, which id's `PR_UglyValueString` would read past an array
    /// for: an entity, a string, a function or a field.
    BadValue {
        /// The field or global.
        name: String,
    },
    /// Linking a read edict into the world failed (`SV_LinkEdict`).
    Link(String),
    /// Hexen II's "The game could not be loaded properly!": a level state's part that does
    /// not read (H2-16.4).
    Unreadable,
    /// `EDICT_NUM: bad number <n>`: an edict number outside the array, in a Hexen II level
    /// state (H2-16.4).
    BadNumber(i32),
    /// A level state's effects that do not write or read (H2-15).
    Effects(EffectsFileError),
    /// A function the restore runs failed: Hexen II's `ClientReEnter` (H2-16.5).
    Run(String),
}

impl core::fmt::Display for SaveError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotPlaying => f.write_str("Not playing a local game."),
            Self::Multiplayer => f.write_str("Can't save multiplayer games."),
            Self::Added => f.write_str("Can't save a game with added programs."),
            Self::DeadPlayer => f.write_str("Can't savegame with a dead player"),
            Self::Version(version) => {
                write!(f, "Savegame is version {version}, not {SAVEGAME_VERSION}")
            }
            Self::Truncated => f.write_str("the saved game ends in its header"),
            Self::BlockOverflow => f.write_str("Loadgame buffer overflow"),
            Self::NoBrace => f.write_str("First token isn't a brace"),
            Self::TooManyEdicts => f.write_str("the saved game has more edicts than the world"),
            Self::Parse(error) => write!(f, "{error}"),
            Self::BadValue { name } => write!(f, "{name} names nothing"),
            Self::Link(error) => write!(f, "linking an edict: {error}"),
            Self::Unreadable => f.write_str("The game could not be loaded properly!"),
            Self::BadNumber(n) => write!(f, "EDICT_NUM: bad number {n}"),
            Self::Effects(error) => write!(f, "{error}"),
            Self::Run(error) => f.write_str(error),
        }
    }
}

impl core::error::Error for SaveError {}

impl SaveGame {
    /// `Host_Loadgame_f`'s `fscanf`s: the version, the comment, the 16 spawn parms, the skill,
    /// the map, the time and the 64 light styles, each a word after any white space; the rest
    /// is the blocks (PHYS-10.5).
    ///
    /// # Errors
    ///
    /// [`SaveError::Version`] for a version other than 5, [`SaveError::Truncated`] for a file
    /// that ends first.
    pub fn read(text: &[u8]) -> Result<Self, SaveError> {
        let mut words = Words { text, pos: 0 };
        let version = words.next().map(c_scan_int).ok_or(SaveError::Truncated)?;
        if version != SAVEGAME_VERSION {
            return Err(SaveError::Version(version));
        }
        let comment = words.next().ok_or(SaveError::Truncated)?.to_vec();
        let mut parms = [0.0; NUM_SPAWN_PARMS];
        for parm in &mut parms {
            *parm = words.next().map(c_atof).ok_or(SaveError::Truncated)?;
        }
        // "this silliness is so we can load 1.06 save files, which have float skill values"
        let skill = words.next().map(c_atof).ok_or(SaveError::Truncated)?;
        let skill = truncate(skill + SAVED_SKILL_NUDGE);
        let map = words.next().ok_or(SaveError::Truncated)?;
        let map = String::from_utf8_lossy(map).into_owned();
        let time = words.next().map(c_atof).ok_or(SaveError::Truncated)?;
        let lightstyles = (0..MAX_LIGHTSTYLES)
            .map(|_| words.next().map(<[u8]>::to_vec).ok_or(SaveError::Truncated))
            .collect::<Result<_, _>>()?;
        // The `%s\n` before the blocks skips the white space after the last style.
        words.skip_space();
        let blocks = text.get(words.pos..).unwrap_or_default().to_vec();
        Ok(Self {
            comment,
            parms,
            skill,
            map,
            time,
            lightstyles,
            blocks,
        })
    }
}

impl World {
    /// `Host_Savegame_f`'s file for this world (PHYS-10.5): version 5, the comment, the
    /// client's spawn parms, skill 1, the map, the time, the light styles (`m` for one not
    /// set), the globals `ED_WriteGlobals` writes, then `ED_Write` of every edict below
    /// `num_edicts`.
    ///
    /// # Errors
    ///
    /// [`SaveError::Multiplayer`] with more than one client slot, [`SaveError::DeadPlayer`]
    /// while an active client's health is 0 or less, [`SaveError::Added`] with added programs, and
    /// [`SaveError::BadValue`] for a value that names nothing.
    pub fn save_game(&self, progs: &Progs<'_>) -> Result<Vec<u8>, SaveError> {
        self.check_savable()?;
        let mut bytes = Vec::new();
        let line = |out: &mut Vec<u8>, text: &[u8]| {
            out.extend_from_slice(text);
            out.push(b'\n');
        };
        line(&mut bytes, SAVEGAME_VERSION.to_string().as_bytes());
        line(&mut bytes, &self.savegame_comment(progs));
        let parms = self
            .server
            .clients
            .get(ClientId::FIRST)
            .map_or_default(|slot| slot.spawn_parms.floats());
        for parm in parms {
            line(&mut bytes, format_f(f64::from(parm)).as_bytes());
        }
        // `current_skill`: the world plays at skill 1.
        line(&mut bytes, b"1");
        line(&mut bytes, self.map.as_bytes());
        line(&mut bytes, format_f(self.time()).as_bytes());
        for style in 0..MAX_LIGHTSTYLES {
            line(
                &mut bytes,
                self.light_style(style).unwrap_or("m").as_bytes(),
            );
        }
        self.write_globals(progs, &mut bytes)?;
        for n in 0..self.machine.edicts().num_edicts() {
            self.write_edict(progs, n, &mut bytes)?;
        }
        bytes.extend_from_slice(&self.server.saved_lines());
        Ok(bytes)
    }

    /// `Host_Loadgame_f` after `SV_SpawnServer` has spawned `save.map` into this world: the
    /// light styles, the globals, each edict cleared and read back, the free ones left free and
    /// the others linked, `num_edicts`, the time and the client's spawn parms; the client then
    /// connects with no `SetNewParms`, `ClientConnect` or `PutClientInServer` (PHYS-10.5).
    ///
    /// # Errors
    ///
    /// [`SaveError`] for a block that does not read or an edict that does not link.
    pub fn restore(&mut self, progs: &Progs<'_>, save: &SaveGame) -> Result<(), SaveError> {
        // A saved game's edicts are not the map's: no map entity is in the game.
        self.map_entities = super::map_entities::MapEntities::default();
        self.server.restore_styles(&save.lightstyles);
        let (mut rest, lines) = split_saved(&save.blocks);
        // The names first, since an entity may have a model that was added late (FTEBI-30.12).
        self.call(progs).restore_lines(lines);
        let mut entnum: Option<usize> = None;
        let mut linked = Vec::new();
        loop {
            let (block, after) = next_block(rest)?;
            rest = after;
            let mut parser = Parser::new(block, ParseRules::Quake);
            match parser.next_token() {
                Token::End => break,
                Token::Word(word) if word == b"{" => {}
                Token::Word(_) => return Err(SaveError::NoBrace),
            }
            let Some(n) = entnum else {
                self.parse_globals(progs, &mut parser)?;
                entnum = Some(0);
                continue;
            };
            if self.machine.edicts().is_free(EdictNumber::new(n)).is_none() {
                return Err(SaveError::TooManyEdicts);
            }
            let number = EdictNumber::new(n);
            self.machine.edicts_mut().clear_edict(number);
            let mut spawner =
                Spawner::new(self, progs, ServerState::Loading, SpawnWatch::Unwatched);
            let init = parser
                .parse_saved_edict(&mut spawner, EdictNumber::new(n))
                .map_err(SaveError::Parse)?;
            if init {
                linked.push(n);
            } else {
                // `ED_ParseEdict`: `if (!init) ent->free = true;`
                self.machine.edicts_mut().free(number, 0.0);
            }
            entnum = Some(n.saturating_add(1));
        }
        self.machine
            .edicts_mut()
            .set_num_edicts(entnum.unwrap_or(0));
        self.server.builtins.engine_mut().clock = f64::from(save.time);
        let mut call = self.call(progs);
        for n in linked {
            call.link(n).map_err(|e| SaveError::Link(e.to_string()))?;
        }
        if let Some(slot) = self.server.clients.get_mut(ClientId::FIRST) {
            slot.spawn_parms = save.parms.into();
        }
        self.server.loaded = true;
        Ok(())
    }

    /// `Host_Savegame_f`'s refusals (PHYS-10.5, H2-16.8): no client in the game, more than one
    /// client slot (`if (svs.maxclients != 1)`), or an active client whose health is 0 or less. A
    /// game with added programs is refused too (FTEVM-24.11).
    pub(super) fn check_savable(&self) -> Result<(), SaveError> {
        if !self.is_spawned(ClientId::FIRST) {
            return Err(SaveError::NotPlaying);
        }
        if self.maxplayers().is_multiplayer() {
            return Err(SaveError::Multiplayer);
        }
        let clients = &self.server.clients;
        for (id, slot) in clients.iter() {
            if slot.is_active() && self.field(id.edict(), "health").as_f32() <= 0.0 {
                return Err(SaveError::DeadPlayer);
            }
        }
        if self.added_programs().is_empty() {
            Ok(())
        } else {
            Err(SaveError::Added)
        }
    }

    /// `ED_ParseGlobals`: each key a global by name, `ED_FindGlobal`, its value through
    /// `ED_ParseEpair` into the globals; a key naming no global is passed over.
    pub(super) fn parse_globals(
        &mut self,
        progs: &Progs<'_>,
        parser: &mut Parser<'_>,
    ) -> Result<(), SaveError> {
        loop {
            let key = match parser.next_token() {
                Token::Word(word) if word == b"}" => break,
                Token::Word(word) => word,
                Token::End => return Err(SaveError::Parse(SpawnError::EofInEntity)),
            };
            let value = match parser.next_token() {
                Token::Word(word) if word == b"}" => {
                    return Err(SaveError::Parse(SpawnError::BraceWithoutData));
                }
                Token::Word(word) => word,
                Token::End => return Err(SaveError::Parse(SpawnError::EofInEntity)),
            };
            let first = InProgram::Number(ProgramNumber::FIRST);
            let Some(def) = self.machine.find_global(progs, &key, first) else {
                continue;
            };
            let field = FieldDef {
                slot: usize::try_from(def.ofs).unwrap_or(usize::MAX),
                kind: self.edict_printer(progs).value_type(def.def_type()),
            };
            let mut spawner =
                Spawner::new(self, progs, ServerState::Loading, SpawnWatch::Unwatched);
            parse_value(&mut spawner, field, &value, &mut |host, slot, value| {
                if let Ok(slot) = i32::try_from(slot) {
                    // A slot past the globals is not written.
                    let _written = host.world.machine.set_global(slot, value);
                }
            })
            .map_err(SaveError::Parse)?;
        }
        Ok(())
    }

    /// `Host_SavegameComment`: the level's name, the world's `message`, from the start and
    /// `kills:%3i/%3i` from 22, in 39 characters, every space an `_`.
    fn savegame_comment(&self, progs: &Progs<'_>) -> Vec<u8> {
        let mut text = vec![b' '; SAVEGAME_COMMENT_LENGTH];
        let message = self
            .string_value(progs, self.field(0, "message"))
            .unwrap_or_default();
        for (at, byte) in text.iter_mut().zip(message) {
            *at = byte;
        }
        let kills = format!(
            "kills:{:3}/{:3}",
            truncate(self.global_f32("killed_monsters")),
            truncate(self.global_f32("total_monsters"))
        );
        for (at, byte) in text.iter_mut().skip(SAVEGAME_KILLS_AT).zip(kills.bytes()) {
            *at = byte;
        }
        text.into_iter()
            .map(|b| if b == b' ' { b'_' } else { b })
            .collect()
    }

    /// `ED_WriteGlobals`: `{`, each global marked `DEF_SAVEGLOBAL` of type string, float or
    /// entity as `"name" "value"`, `}`.
    pub(super) fn write_globals(
        &self,
        progs: &Progs<'_>,
        out: &mut Vec<u8>,
    ) -> Result<(), SaveError> {
        out.extend_from_slice(b"{\n");
        for def in self.machine.global_defs(progs, ProgramNumber::FIRST) {
            if !def.is_save_global() {
                continue;
            }
            // Only a type that is ev_string, ev_float or ev_entity is written, and of FTE's its
            // number types (FTEVM-19.3).
            let kind = self.edict_printer(progs).value_type(def.def_type());
            match kind {
                ValueType::Id(Etype::String | Etype::Float | Etype::Entity)
                | ValueType::Number(_) => {}
                ValueType::Id(_) | ValueType::Other(_) => continue,
            }
            let name = progs.string(def.s_name).unwrap_or_default();
            let first = i32::try_from(def.ofs).unwrap_or(i32::MAX);
            let values: Vec<Slot> = (first..)
                .take(kind.slot_count())
                .map(|slot| self.machine.global(slot).unwrap_or(Slot::ZERO))
                .collect();
            let text = self.ugly_value(progs, kind, &values, name, References::Kept)?;
            write_pair(out, name, &text);
        }
        out.extend_from_slice(b"}\n");
        Ok(())
    }

    /// `ED_Write`: `{`, then for a used edict each field but the first, but one whose name's
    /// last but one character is `_` (`_x`, `_y`, `_z`; in Hexen II only when the last is `x`,
    /// `y` or `z`, H2-16.3) and but one whose slots are all 0, as `"name" "value"`; `}`.
    pub(super) fn write_edict(
        &self,
        progs: &Progs<'_>,
        n: usize,
        out: &mut Vec<u8>,
    ) -> Result<(), SaveError> {
        out.extend_from_slice(b"{\n");
        let number = EdictNumber::new(n);
        let hexen2 = match self.game() {
            Game::Hexen2 => true,
            Game::Quake | Game::QuakeWorld => false,
        };
        if self.machine.edicts().is_free(number) != Some(true) {
            for def in progs.field_defs().iter().skip(1) {
                let name = progs.string(def.s_name).unwrap_or_default();
                let component = match name.len().checked_sub(2).and_then(|at| name.get(at..)) {
                    Some([b'_', last]) => !hexen2 || (b'x'..=b'z').contains(last),
                    _ => false,
                };
                if component {
                    continue;
                }
                let first = usize::try_from(def.ofs).unwrap_or(usize::MAX);
                let kind = self.edict_printer(progs).value_type(def.def_type());
                let values: Vec<Slot> = (0..kind.slot_count())
                    .map(|i| self.slot_of(n, FieldOffset::new(first.saturating_add(i))))
                    .collect();
                if values.iter().all(|v| v.bits() == 0) {
                    continue;
                }
                let text = self.ugly_value(progs, kind, &values, name, References::Removed)?;
                write_pair(out, name, &text);
            }
            // NET-6.8: "save entity alpha manually when progs.dat doesn't know about alpha".
            let alpha = self.server.messages.alpha(n);
            if !hexen2 && progs.ed_find_field(b"alpha").is_none() && alpha != EntAlpha::DEFAULT {
                write_pair(out, b"alpha", format!("{:.6}", alpha.to_save()).as_bytes());
            }
        }
        out.extend_from_slice(b"}\n");
        Ok(())
    }

    /// What reads and prints the world's edicts.
    pub(crate) fn edict_printer<'a>(&'a self, progs: &'a Progs<'_>) -> EdictPrinter<'a> {
        EdictPrinter {
            machine: &self.machine,
            progs,
            strings: &self.server.builtins.engine().strings,
        }
    }

    /// Field slot `slot` of edict `n`, 0 past the fields.
    pub(crate) fn slot_of(&self, n: usize, slot: FieldOffset) -> Slot {
        self.machine
            .edicts()
            .field(EdictNumber::new(n), slot.index())
            .unwrap_or(Slot::ZERO)
    }

    /// The system field `name` of edict `n`.
    pub(crate) fn field(&self, n: usize, name: &str) -> Slot {
        self.field_slot(name)
            .map_or(Slot::ZERO, |slot| self.slot_of(n, FieldOffset::new(slot)))
    }

    /// The system global `name` as a float, 0 for one the progs does not have.
    fn global_f32(&self, name: &str) -> f32 {
        self.defs()
            .global_by_name(name)
            .and_then(|var| i32::try_from(var.slot).ok())
            .and_then(|slot| self.machine.global(slot).ok())
            .map_or(0.0, Slot::as_f32)
    }

    /// The text of the string value `value`: a string-table offset, or an engine string.
    pub(crate) fn string_value(&self, progs: &Progs<'_>, value: Slot) -> Option<Vec<u8>> {
        self.edict_printer(progs).string(value)
    }

    /// `PR_UglyValueString`: a string's text, an entity's edict number, a function's or a
    /// field's name, `void`, a float `%f`, a vector three `%f`s, `bad type <n>` otherwise.
    /// Hexen II's writes at most 511 bytes, `q_snprintf (line, sizeof(line), ...)` into
    /// `char line[512]`, and its entity number is 0 for an edict past `num_edicts`, and for a
    /// free one when `references` are removed (H2-16.3).
    fn ugly_value(
        &self,
        progs: &Progs<'_>,
        kind: ValueType,
        values: &[Slot],
        name: &[u8],
        references: References,
    ) -> Result<Vec<u8>, SaveError> {
        let mut text = self.ugly_text(progs, kind, values, name, references)?;
        match self.game() {
            Game::Hexen2 => {
                text.truncate(HEXEN2_VALUE_LINE);
            }
            Game::Quake | Game::QuakeWorld => {}
        }
        Ok(text)
    }

    /// [`World::ugly_value`]'s text before Hexen II's limit.
    fn ugly_text(
        &self,
        progs: &Progs<'_>,
        kind: ValueType,
        values: &[Slot],
        name: &[u8],
        references: References,
    ) -> Result<Vec<u8>, SaveError> {
        let first = values.first().copied().unwrap_or(Slot::ZERO);
        let bad = || SaveError::BadValue {
            name: String::from_utf8_lossy(name).into_owned(),
        };
        let etype = match kind {
            ValueType::Id(etype) => etype,
            ValueType::Number(kind) => {
                return Ok(Number::from_slots(kind, values).to_string().into_bytes());
            }
            // A type the engine's tables do not have.
            ValueType::Other(raw) => return Ok(format!("bad type {raw}").into_bytes()),
        };
        Ok(match etype {
            Etype::String => self.string_value(progs, first).ok_or_else(bad)?,
            Etype::Entity => {
                let edicts = self.machine.edicts();
                let number = edicts.num_for_edict(EntityRef::from(first));
                let index = match self.game() {
                    Game::Hexen2 => {
                        // H2-16.3: NUM_FOR_EDICT's `return 0;` for a bad pointer, and for a freed
                        // edict `if (e->free && RemoveBadReferences)`.
                        number.ok().map_or(0, |number| {
                            let free = edicts.is_free(number) == Some(true);
                            let past = number.index() >= edicts.num_edicts();
                            if past || (free && references == References::Removed) {
                                0
                            } else {
                                number.index()
                            }
                        })
                    }
                    Game::Quake | Game::QuakeWorld => number.map_err(|_| bad())?.index(),
                };
                index.to_string().into_bytes()
            }
            Etype::Function => {
                let index = usize::try_from(first.as_i32()).map_err(|_| bad())?;
                let function = progs.functions().get(index).ok_or_else(bad)?;
                progs.string(function.s_name).ok_or_else(bad)?.to_vec()
            }
            Etype::Field => {
                let ofs = u32::try_from(first.as_i32()).map_err(|_| bad())?;
                let def = progs.ed_field_at_ofs(ofs).ok_or_else(bad)?;
                progs.string(def.s_name).ok_or_else(bad)?.to_vec()
            }
            Etype::Void => b"void".to_vec(),
            Etype::Float => format_f(f64::from(first.as_f32())).into_bytes(),
            Etype::Vector => {
                let mut text = String::new();
                for (i, value) in values.iter().enumerate() {
                    if i > 0 {
                        text.push(' ');
                    }
                    text.push_str(&format_f(f64::from(value.as_f32())));
                }
                text.into_bytes()
            }
            // FTEVM-19.3: `%#x`, of a pointer that is not 0.
            Etype::Pointer if self.machine.edicts().layout().profile().runs_fte_vm() => {
                format!("{:#x}", first.bits()).into_bytes()
            }
            Etype::Pointer => b"bad type 7".to_vec(),
        })
    }
}

/// Whether `PR_UglyValueString` writes an entity that is free as 0, Hexen II's
/// `RemoveBadReferences`, which `ED_Write` sets and `ED_WriteGlobals` does not (H2-16.3).
#[derive(Clone, Copy, PartialEq, Eq)]
enum References {
    Kept,
    Removed,
}

/// `char line[512]`: the most bytes Hexen II's `PR_UglyValueString` writes (H2-16.3).
const HEXEN2_VALUE_LINE: usize = 511;

/// `fprintf (f,"\"%s\" ",name); fprintf (f,"\"%s\"\n", value);`
fn write_pair(out: &mut Vec<u8>, name: &[u8], value: &[u8]) {
    out.push(b'"');
    out.extend_from_slice(name);
    out.extend_from_slice(b"\" \"");
    out.extend_from_slice(value);
    out.extend_from_slice(b"\"\n");
}

/// C's `(int)` of a float, toward zero; 0 for NaN, saturated past the range.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec PHYS-10.5: C's (int) cast toward zero of a saved count or skill"
)]
fn truncate(value: f32) -> i32 {
    value as i32
}

/// `fscanf`'s `%i` of a word: an optional sign and decimal digits; 0 for none.
fn c_scan_int(word: &[u8]) -> i32 {
    let text = String::from_utf8_lossy(word);
    let end = text
        .char_indices()
        .find(|&(i, c)| !(c.is_ascii_digit() || (i == 0 && (c == '-' || c == '+'))))
        .map_or(text.len(), |(i, _)| i);
    text.get(..end).and_then(|n| n.parse().ok()).unwrap_or(0)
}

/// The words of a saved game's header, as `fscanf`'s `%s` and `%f` read them: each run of
/// bytes that are not white space.
struct Words<'a> {
    text: &'a [u8],
    pos: usize,
}

impl<'a> Words<'a> {
    fn skip_space(&mut self) {
        while self.text.get(self.pos).is_some_and(u8::is_ascii_whitespace) {
            self.pos = self.pos.saturating_add(1);
        }
    }

    fn next(&mut self) -> Option<&'a [u8]> {
        self.skip_space();
        let start = self.pos;
        while self
            .text
            .get(self.pos)
            .is_some_and(|b| !b.is_ascii_whitespace())
        {
            self.pos = self.pos.saturating_add(1);
        }
        (self.pos > start)
            .then(|| self.text.get(start..self.pos))
            .flatten()
    }
}

/// `Host_Loadgame_f`'s read of one block: bytes up to and including the first `}`, or to a
/// zero byte, which ends the block and is passed over, or to the end; the block, and what
/// follows it.
///
/// # Errors
///
/// [`SaveError::BlockOverflow`] for a block of 32767 bytes or more.
pub(super) fn next_block(rest: &[u8]) -> Result<(&[u8], &[u8]), SaveError> {
    let end = rest
        .iter()
        .position(|&b| b == b'}' || b == 0)
        .map_or(rest.len(), |i| {
            if rest.get(i) == Some(&b'}') {
                i.saturating_add(1)
            } else {
                i
            }
        });
    if end >= SAVEGAME_BLOCK.saturating_sub(1) {
        return Err(SaveError::BlockOverflow);
    }
    let (block, after) = rest.split_at(end);
    // `if (r == EOF || !r) break;` ends the block; `while (!feof(f))` reads on after it.
    let after = after.strip_prefix(&[0]).unwrap_or(after);
    Ok((block, after))
}

#[cfg(test)]
mod tests;
