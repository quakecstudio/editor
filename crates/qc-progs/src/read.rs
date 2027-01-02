// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_edict.c, PR_LoadProgs, ED_GlobalAtOfs, ED_FieldAtOfs, ED_FindField, ED_FindGlobal, ED_FindFunction

//! The zero-copy reader: id's `PR_LoadProgs` with the checks of PROGS-15, and the lookups of
//! `pr_edict.c` that find a definition or function by name or slot.

mod error;
mod extents;
mod table;

pub use error::{ReadError, StringSite};
use extents::{Extents, fte_layout};
pub use table::{Table, TableIter};

use core::ops::Range;
use std::collections::HashMap;

use qc_types::Slot;

use crate::hexen2_opcode::Hexen2Opcode;
use crate::limits::LIMIT_MAX_PARMS;
use crate::opcode::Opcode;
use crate::records::{
    Def, Format, Function, Header, PROGS_HEADER_SIZE, PROGS_VERSION, Record, Statement,
};
use crate::records::{FteHeader, PROGS_FTE_HEADER_SIZE, PROGS_VERSION_FTE};
use crate::{Definitions, Game, Layout, LayoutTable, TableId};
use qs_bytes::crc::crc_block;

#[cfg(test)]
mod tests;

/// Which header CRC a read requires.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderCrc {
    /// A CRC of `game`'s system definitions, refusing any other: [`crate::PROGS_HEADER_CRC`] for
    /// Quake (PROGS-3.2), 54730 for QuakeWorld (QW-1.2), one of Hexen II's three (H2-1.1).
    Of(Game),
    /// None: opens a mod whose system definitions differ from every game's (PROGS-15.8).
    Unchecked,
}

/// Options for [`Progs::read_with`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadOptions {
    /// The header CRC the file must have.
    pub header_crc: HeaderCrc,
}

impl ReadOptions {
    /// No header CRC required (PROGS-15.8).
    pub const UNCHECKED: Self = Self {
        header_crc: HeaderCrc::Unchecked,
    };

    /// A header CRC of `game` required, as its engine requires it (PROGS-3.2, QW-1.2, H2-1.1).
    #[must_use]
    pub const fn of(game: Game) -> Self {
        Self {
            header_crc: HeaderCrc::Of(game),
        }
    }
}

impl Default for ReadOptions {
    /// Quake's header CRC required, as id's engine does (PROGS-15.8).
    fn default() -> Self {
        Self::of(Game::Quake)
    }
}

/// A loaded progs.dat: the header and a zero-copy view of every table.
///
/// Implements PROGS-1 to PROGS-15, and for version 7 PROGS-19 to PROGS-21. Every
/// record reads back exactly as stored (PROGS-14).
#[derive(Clone, Debug)]
pub struct Progs<'a> {
    bytes: &'a [u8],
    format: Format,
    header: Header,
    fte_header: Option<FteHeader>,
    extents: Extents,
    /// The number of the first field definition of each name: a game finds fields by name many times
    /// for each entity in each frame.
    field_names: HashMap<&'a [u8], usize>,
    /// The same for the global definitions.
    global_names: HashMap<&'a [u8], usize>,
    /// The same for the functions.
    function_names: HashMap<&'a [u8], usize>,
}

impl<'a> Progs<'a> {
    /// Loads a progs.dat with the default options, id's `PR_LoadProgs`.
    ///
    /// # Errors
    ///
    /// The first check of PROGS-15.5 the file fails, as a [`ReadError`].
    pub fn read(bytes: &'a [u8]) -> Result<Self, ReadError> {
        Self::read_with(bytes, ReadOptions::default())
    }

    /// Loads a progs.dat, id's `PR_LoadProgs`, with the checks of PROGS-15 in the order of
    /// PROGS-15.5, PROGS-15.9 and PROGS-21.9.
    ///
    /// # Errors
    ///
    /// The first check the file fails, as a [`ReadError`].
    pub fn read_with(bytes: &'a [u8], options: ReadOptions) -> Result<Self, ReadError> {
        let too_short = |needed| ReadError::TooShort {
            len: bytes.len(),
            needed,
        };
        let header = Header::decode(bytes).ok_or_else(|| too_short(PROGS_HEADER_SIZE))?;
        let format = match header.version {
            PROGS_VERSION => Format::V6,
            PROGS_VERSION_FTE => {
                if bytes.len() < PROGS_FTE_HEADER_SIZE {
                    return Err(too_short(PROGS_FTE_HEADER_SIZE));
                }
                // Resolved to the 16-bit or 32-bit layout once the CRC is checked.
                Format::Fte16
            }
            version => return Err(ReadError::WrongVersion { version }),
        };
        if let HeaderCrc::Of(game) = options.header_crc
            && game.definitions_of(header.crc).is_none()
        {
            return Err(ReadError::HeaderCrc { crc: header.crc });
        }
        let (format, fte_header) = fte_layout(bytes, format)?;

        let extents = Extents::of(bytes, &header, format, fte_header.as_ref())?;
        let mut progs = Self {
            bytes,
            format,
            header,
            fte_header,
            extents,
            field_names: HashMap::new(),
            global_names: HashMap::new(),
            function_names: HashMap::new(),
        };
        progs.check_field_defs()?;
        progs.check_string_refs()?;
        progs.check_parm_counts()?;
        for (index, def) in progs.field_defs().iter().enumerate() {
            if let Some(name) = progs.string(def.s_name) {
                progs.field_names.entry(name).or_insert(index);
            }
        }
        for (index, def) in progs.global_defs().iter().enumerate() {
            if let Some(name) = progs.string(def.s_name) {
                progs.global_names.entry(name).or_insert(index);
            }
        }
        for (index, function) in progs.functions().iter().enumerate() {
            if let Some(name) = progs.string(function.s_name) {
                progs.function_names.entry(name).or_insert(index);
            }
        }
        Ok(progs)
    }

    /// PROGS-3.4: no field definition has `DEF_SAVEGLOBAL`.
    fn check_field_defs(&self) -> Result<(), ReadError> {
        for (index, def) in self.field_defs().iter().enumerate() {
            if def.is_save_global() {
                return Err(ReadError::FieldDefSaveGlobal { index });
            }
        }
        Ok(())
    }

    /// PROGS-15.3 and PROGS-15.4, in the order of PROGS-15.9.
    fn check_string_refs(&self) -> Result<(), ReadError> {
        for (index, def) in self.global_defs().iter().enumerate() {
            self.check_string_ref(StringSite::GlobalDefName(index), def.s_name)?;
        }
        for (index, def) in self.field_defs().iter().enumerate() {
            self.check_string_ref(StringSite::FieldDefName(index), def.s_name)?;
        }
        for (index, function) in self.functions().iter().enumerate() {
            self.check_string_ref(StringSite::FunctionName(index), function.s_name)?;
            self.check_string_ref(StringSite::FunctionFile(index), function.s_file)?;
        }
        Ok(())
    }

    fn check_string_ref(&self, site: StringSite, offset: i32) -> Result<(), ReadError> {
        let tail = usize::try_from(offset)
            .ok()
            .and_then(|start| self.strings().get(start..))
            .filter(|tail| !tail.is_empty())
            .ok_or(ReadError::StringOutOfRange { site, offset })?;
        if tail.contains(&0) {
            Ok(())
        } else {
            Err(ReadError::UnterminatedString { site, offset })
        }
    }

    /// PROGS-15.6: no function has more than 8 parameters.
    fn check_parm_counts(&self) -> Result<(), ReadError> {
        let max = i32::from(LIMIT_MAX_PARMS);
        for (index, function) in self.functions().iter().enumerate() {
            if function.numparms > max {
                return Err(ReadError::TooManyParms {
                    index,
                    numparms: function.numparms,
                });
            }
        }
        Ok(())
    }

    /// The whole file as loaded.
    #[must_use]
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// The file's layout.
    #[must_use]
    pub const fn format(&self) -> Format {
        self.format
    }

    /// The version 6 header fields as stored (PROGS-2.1).
    #[must_use]
    pub const fn header(&self) -> &Header {
        &self.header
    }

    /// The version 7 header fields as stored (PROGS-19.1), for a version 7 file.
    #[must_use]
    pub const fn fte_header(&self) -> Option<&FteHeader> {
        self.fte_header.as_ref()
    }

    /// PROGS-4's CRC of every byte of the file, id's `pr_crc` (PROGS-6.1).
    #[must_use]
    pub fn file_crc(&self) -> u16 {
        crc_block(self.bytes)
    }

    fn slice(&self, range: &Range<usize>) -> &'a [u8] {
        self.bytes.get(range.clone()).unwrap_or_default()
    }

    fn table<T: Record>(&self, range: &Range<usize>) -> Table<'a, T> {
        let bytes = self.slice(range);
        let len = bytes
            .len()
            .checked_div(T::size(self.format))
            .unwrap_or_default();
        Table::new(bytes, len, self.format)
    }

    /// The statements (PROGS-7).
    #[must_use]
    pub fn statements(&self) -> Table<'a, Statement> {
        self.table(&self.extents.statements)
    }

    /// The game whose system definitions the header CRC names (PROGS-3.2, QW-1.2, H2-1.1);
    /// `None` for a program whose definitions are no game's.
    #[must_use]
    pub fn game(&self) -> Option<Game> {
        Definitions::of_header_crc(self.header().crc).map(Definitions::game)
    }

    /// Whether the program has a sign of ENGT-6.2 or ENGT-6.3: FTE's format, or an opcode that
    /// is FTE's and not its game's.
    pub(crate) fn only_fte_plays(&self) -> bool {
        match self.format() {
            Format::Fte16 | Format::Fte32 => return true,
            Format::V6 | Format::Uhexen2 => {}
        }
        let game = self.game();
        self.statements().into_iter().any(|statement| {
            let ids = Opcode::from_number(statement.op).is_some();
            match game {
                Some(Game::Quake | Game::QuakeWorld) => !ids,
                // ENGT-6.4: HexenWorld's programs have Hexen II's opcodes and their own CRC.
                Some(Game::Hexen2) | None => {
                    !ids && Hexen2Opcode::from_number(statement.op).is_none()
                }
            }
        })
    }

    /// The global definitions (PROGS-9).
    #[must_use]
    pub fn global_defs(&self) -> Table<'a, Def> {
        self.table(&self.extents.global_defs)
    }

    /// The field definitions (PROGS-9).
    #[must_use]
    pub fn field_defs(&self) -> Table<'a, Def> {
        self.table(&self.extents.field_defs)
    }

    /// The functions (PROGS-10).
    #[must_use]
    pub fn functions(&self) -> Table<'a, Function> {
        self.table(&self.extents.functions)
    }

    /// The string table's bytes, padding included (PROGS-11).
    #[must_use]
    pub fn strings(&self) -> &'a [u8] {
        self.slice(&self.extents.strings)
    }

    /// The initial value of every global slot (PROGS-12).
    #[must_use]
    pub fn globals(&self) -> Table<'a, Slot> {
        self.table(&self.extents.globals)
    }

    /// FTE's line number of each statement, when the file has the table (PROGS-21.1).
    #[must_use]
    pub fn line_numbers(&self) -> Option<Table<'a, i32>> {
        self.extents
            .line_numbers
            .as_ref()
            .map(|range| self.table(range))
    }

    /// FTE's names of functions without bodies, in table order (PROGS-21.2).
    pub fn bodyless_functions(&self) -> impl Iterator<Item = &'a [u8]> + use<'a> {
        let names = self.slice(&self.extents.bodyless);
        names
            .strip_suffix(&[0])
            .into_iter()
            .flat_map(|names| names.split(|&byte| byte == 0))
    }

    /// The string at byte offset `offset` of the string table: the bytes up to the next NUL
    /// (PROGS-11.1, PROGS-11.3).
    ///
    /// Returns `None` for an offset outside the table or a string with no NUL before the end
    /// of the table. Run-time strings outside the table (PROGS-11.6) are the VM's to resolve.
    #[must_use]
    pub fn string(&self, offset: i32) -> Option<&'a [u8]> {
        let tail = self.strings().get(usize::try_from(offset).ok()?..)?;
        let end = tail.iter().position(|&byte| byte == 0)?;
        tail.get(..end)
    }

    /// The first global definition whose `ofs` is `ofs`, id's `ED_GlobalAtOfs` (PROGS-9.6).
    #[must_use]
    pub fn ed_global_at_ofs(&self, ofs: u32) -> Option<Def> {
        self.global_defs().iter().find(|def| def.ofs == ofs)
    }

    /// The first field definition whose `ofs` is `ofs`, id's `ED_FieldAtOfs` (PROGS-9.6).
    #[must_use]
    pub fn ed_field_at_ofs(&self, ofs: u32) -> Option<Def> {
        self.field_defs().iter().find(|def| def.ofs == ofs)
    }

    /// The first field definition named `name`, id's `ED_FindField` (PROGS-9.6).
    ///
    /// Names compare byte for byte, as `strcmp` does; `name` ends at its first NUL, if any.
    #[must_use]
    pub fn ed_find_field(&self, name: &[u8]) -> Option<Def> {
        let index = *self.field_names.get(c_string(name))?;
        self.field_defs().get(index)
    }

    /// The first global definition named `name`, id's `ED_FindGlobal` (PROGS-9.6).
    ///
    /// Names compare byte for byte, as `strcmp` does; `name` ends at its first NUL, if any.
    #[must_use]
    pub fn ed_find_global(&self, name: &[u8]) -> Option<Def> {
        let index = *self.global_names.get(c_string(name))?;
        self.global_defs().get(index)
    }

    /// The first function named `name`, id's `ED_FindFunction` (PROGS-9.6).
    ///
    /// Names compare byte for byte, as `strcmp` does; `name` ends at its first NUL, if any.
    #[must_use]
    pub fn ed_find_function(&self, name: &[u8]) -> Option<Function> {
        self.functions().get(self.find_function_index(name)?)
    }

    /// The number of that function.
    #[must_use]
    pub fn find_function_index(&self, name: &[u8]) -> Option<usize> {
        self.function_names.get(c_string(name)).copied()
    }

    /// Where the tables lie and the bytes between them, so writing the file back reproduces
    /// it (PROGS-22.1).
    ///
    /// `None` when two non-empty tables overlap, or one overlaps the header: such a file is
    /// written in qcc's layout instead (PROGS-22.2).
    #[must_use]
    pub fn layout(&self) -> Option<Layout> {
        let mut present: Vec<(TableId, Range<usize>)> = Vec::new();
        let mut empty: Vec<(TableId, u32)> = Vec::new();
        for (table, range) in self.table_extents() {
            if range.is_empty() {
                empty.push((table, u32::try_from(range.start).ok()?));
            } else {
                present.push((table, range));
            }
        }
        present.sort_by_key(|(table, range)| (range.start, *table));
        let header_end = self.format.header_size();
        let mut position = header_end;
        let mut lead = None;
        let mut tables: Vec<LayoutTable> = Vec::new();
        for (table, range) in present {
            if range.start < position {
                return None;
            }
            let gap = self.bytes.get(position..range.start)?.to_vec();
            match tables.last_mut() {
                Some(previous) => previous.gap_after = gap,
                None => lead = Some(gap),
            }
            let pads = match self.format.padded_record_size(table) {
                Some(size) => self
                    .bytes
                    .get(range.clone())?
                    .chunks_exact(size)
                    .filter_map(|record| record.first_chunk().copied())
                    .collect(),
                None => Vec::new(),
            };
            tables.push(LayoutTable {
                table,
                pads,
                gap_after: Vec::new(),
            });
            position = range.end;
        }
        let tail = self.bytes.get(position..)?.to_vec();
        match tables.last_mut() {
            Some(previous) => previous.gap_after = tail,
            None => lead = Some(tail),
        }
        Some(Layout {
            lead: lead.unwrap_or_default(),
            tables,
            empty,
        })
    }

    /// Every table this file has, with where it lies.
    fn table_extents(&self) -> Vec<(TableId, Range<usize>)> {
        let extents = &self.extents;
        let mut tables = vec![
            (TableId::Statements, extents.statements.clone()),
            (TableId::GlobalDefs, extents.global_defs.clone()),
            (TableId::FieldDefs, extents.field_defs.clone()),
            (TableId::Functions, extents.functions.clone()),
            (TableId::Strings, extents.strings.clone()),
            (TableId::Globals, extents.globals.clone()),
        ];
        if self.fte_header.is_some() {
            if let Some(range) = &extents.line_numbers {
                tables.push((TableId::LineNumbers, range.clone()));
            }
            tables.push((TableId::BodylessFunctions, extents.bodyless.clone()));
        }
        tables
    }
}

/// `name` up to its first NUL, as a C string argument would be.
fn c_string(name: &[u8]) -> &[u8] {
    name.split(|&byte| byte == 0).next().unwrap_or_default()
}
