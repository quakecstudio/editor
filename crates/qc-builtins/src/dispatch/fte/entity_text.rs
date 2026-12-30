// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_numentityfields, PF_findentityfield, PF_entityfieldref, PF_entityfieldname, PF_entityfieldtype, PF_getentityfieldstring, PF_putentityfieldstring, PF_loadfromfile, PF_loadfromdata, PF_writetofile, PF_generateentitydata, PF_parseentitydata, PF_eprint, PF_coredump
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_edict.c, ED_Print, PR_RestoreEnt, PR_SaveEnts, PR_SaveCallStack, ED_WriteGlobals

//! The builtins that read the list of an entity's fields, and that write an entity as text and read it
//! back (FTEBI-16).

use qc_edict::EdictNumber;
use qc_progs::Def;
use qc_vm::convert::{float_to_uint, int_to_float};
use qc_vm::{ErrorKind, ProgramNumber};

use super::{Call, Outcome};
use crate::error::BuiltinError;
use crate::fte::Function;
use crate::fte::files::clean_path;
use crate::fte::value::{EntityWords, FteType, Pairs, Reading};
use qs_bytes::cursor::Cursor;

/// `sizeof(buffer)` of `PF_generateentitydata` and `PF_writetofile`.
const ENTITY_TEXT: usize = 65536;
/// `sizeof(buffer)` of `SV_SaveSpawnparmsClient`.
const KEPT_PLAYER: usize = 65536 * 4;
/// `char *buffer = BZ_Malloc(max)` of `PF_eprint`.
const PRINTED_ENTITY: usize = 1024 * 1024;
/// `size` of `PF_coredump`.
const CORE: usize = 1024 * 1024 * 8;
/// What `drawflags` starts at.
const DRAWFLAGS: f32 = 96.0;
/// What each `dimension_` field starts at.
const DIMENSION: f32 = 255.0;

/// Where `ED_Print` writes a field's value.
const NAME_COLUMN: usize = 15;

/// How far an entity's text goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Restored {
    /// There is none.
    None,
    /// It has no `}`.
    Unfinished,
    /// Up to this byte.
    To(usize),
}

impl Call<'_, '_, '_> {
    /// Answers the functions of this module.
    pub(super) fn entity_texts(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::Numentityfields => {
                let count = self.values().fields().len();
                self.return_float(int_to_float(i32::try_from(count).unwrap_or(i32::MAX)))
            }
            Function::Findentityfield => self.findentityfield(),
            Function::Entityfieldref => self.entityfieldref(),
            Function::Entityfieldname => self.entityfieldname(),
            Function::Entityfieldtype => self.entityfieldtype(),
            Function::Getentityfieldstring => self.getentityfieldstring(),
            Function::Putentityfieldstring => self.putentityfieldstring(),
            Function::Loadfromfile => self.loadfromfile(),
            Function::Loadfromdata => self.loadfromdata(),
            Function::Writetofile => self.writetofile(),
            Function::Generateentitydata => self.generateentitydata(),
            Function::Parseentitydata => self.parseentitydata(),
            Function::Eprint => self.eprint(),
            Function::Coredump => self.coredump(),
            _ => return None,
        })
    }

    /// The field whose place in the list is parameter 0 (FTEBI-16.1).
    fn listed_field(&mut self) -> Result<Option<(Vec<u8>, Def)>, BuiltinError> {
        let place = float_to_uint(self.float(0)?);
        let Ok(place) = usize::try_from(place) else {
            return Ok(None);
        };
        Ok(self.values().fields().into_iter().nth(place))
    }

    fn findentityfield(&mut self) -> Outcome {
        let wanted = self.string(0)?;
        let place = self
            .values()
            .fields()
            .iter()
            .position(|(name, _)| *name == wanted);
        let place = i32::try_from(place.unwrap_or(0)).unwrap_or(0);
        self.return_float(int_to_float(place))
    }

    fn entityfieldref(&mut self) -> Outcome {
        let field = self.listed_field()?;
        self.return_int(field.map_or(0, |(_, def)| def.ofs.cast_signed()))
    }

    fn entityfieldname(&mut self) -> Outcome {
        match self.listed_field()? {
            Some((name, _)) => self.return_string(name),
            None => self.return_int(0),
        }
    }

    fn entityfieldtype(&mut self) -> Outcome {
        let field = self.listed_field()?;
        let etype = field.map_or(0, |(_, def)| def.def_type().number());
        self.return_float(f32::from(etype))
    }

    fn getentityfieldstring(&mut self) -> Outcome {
        let field = self.listed_field()?;
        let entity = self.edict(1)?;
        let Some((name, def)) = field else {
            return self.return_int(0);
        };
        let value = self.values().field(entity, def);
        // Values that a new entity has are not told.
        #[expect(
            clippy::float_cmp_const,
            reason = "spec FTEBI-16.7: FTE tests the float for this number"
        )]
        let is_first = match name.as_slice() {
            b"drawflags" => value.float() == DRAWFLAGS,
            b"uniquespawnid" => true,
            b"dimension_solid" | b"dimension_hit" | b"dimension_see" | b"dimension_seen" => {
                value.float() == DIMENSION
            }
            // The other fields only by their first slot, whatever their type.
            _ => value.int() == 0,
        };
        if is_first {
            return self.return_int(0);
        }
        let text = self.values().text(FteType::of(def), value);
        self.return_string(text)
    }

    fn putentityfieldstring(&mut self) -> Outcome {
        let field = self.listed_field()?;
        let entity = self.edict(1)?;
        let text = self.string(2)?;
        let Some((_, def)) = field else {
            return self.return_float(0.0);
        };
        let mut values = self.values();
        let read = values.read(FteType::of(def), &text, Reading::Loose);
        if let Some(value) = read.value {
            values.set_field(entity, def, value);
        }
        self.return_float(f32::from(u8::from(read.is_right)))
    }

    /// `PR_RestoreEnt`: sets `entity`, or a new one, from the text of an entity (FTEBI-16.6).
    fn restore(
        &mut self,
        text: &[u8],
        entity: Option<EdictNumber>,
    ) -> Result<Restored, BuiltinError> {
        let mut words = Cursor { text, at: 0 };
        let Some(word) = words.next_word().filter(|word| !word.is_empty()) else {
            return Ok(Restored::None);
        };
        if word != b"{" {
            self.print(b"PR_RestoreEnt: with no opening brace");
            return Ok(Restored::None);
        }
        let entity = match entity {
            Some(entity) => {
                if self.is_free(entity) {
                    self.context.machine().edicts_mut().clear_edict(entity);
                    self.start_entity(entity);
                }
                entity
            }
            None => self.spawn_entity()?,
        };
        let start = words.at;
        let rest = text.get(start..).unwrap_or_default();
        Ok(match self.read_entity(entity, rest) {
            Some(length) => Restored::To(start.saturating_add(length)),
            None => Restored::Unfinished,
        })
    }

    /// `ED_ParseEdict`: sets `entity` from the text after its `{`, and gives the length up to the
    /// `}` and with it, `None` when there is no `}`. An entity without a pair is a free one.
    pub fn read_entity(&mut self, entity: EdictNumber, text: &[u8]) -> Option<usize> {
        match self.values().read_pairs(entity, text) {
            Pairs::Unfinished => None,
            Pairs::Read { length, has_pair } => {
                if !has_pair {
                    self.context.machine().edicts_mut().mark_free(entity);
                }
                Some(length)
            }
        }
    }

    /// `PR_RestoreEnt` for an entity that the server keeps over a level change: sets `entity` from
    /// `text`.
    pub fn restore_entity(&mut self, entity: EdictNumber, text: &[u8]) -> Outcome {
        self.restore(text, Some(entity)).map(|_end| ())
    }

    /// `PR_SaveEnt`: the text of `entity`, for the server to keep.
    pub fn entity_text(&mut self, entity: EdictNumber) -> Vec<u8> {
        self.saved(entity, KEPT_PLAYER)
    }

    /// Makes an entity of each one in `text`.
    fn restore_all(&mut self, mut text: &[u8]) -> Outcome {
        while let Restored::To(end) = self.restore(text, None)? {
            text = text.get(end..).unwrap_or_default();
        }
        self.return_float(0.0)
    }

    fn loadfromfile(&mut self) -> Outcome {
        let name = self.string(0)?;
        let text = clean_path(&name).and_then(|name| self.engine().fte.host.system().read(&name));
        match text {
            Some(text) => self.restore_all(&text),
            None => self.return_float(-1.0),
        }
    }

    fn loadfromdata(&mut self) -> Outcome {
        let text = self.string(0)?;
        if text.is_empty() {
            return self.return_float(-1.0);
        }
        self.restore_all(&text)
    }

    /// `PR_SaveEnt` into a buffer of `size` bytes.
    fn saved(&mut self, entity: EdictNumber, size: usize) -> Vec<u8> {
        let mut text = self.values().entity_text(entity);
        text.truncate(size.saturating_sub(1));
        text
    }

    fn writetofile(&mut self) -> Outcome {
        let handle = self.float(0)?;
        let entity = self.edict(1)?;
        let text = self.saved(entity, ENTITY_TEXT);
        self.write_open(handle, &text);
        Ok(())
    }

    fn generateentitydata(&mut self) -> Outcome {
        let entity = self.edict(0)?;
        let text = self.saved(entity, ENTITY_TEXT);
        self.return_string(text)
    }

    fn parseentitydata(&mut self) -> Outcome {
        let entity = self.edict(0)?;
        let text = self.string(1)?;
        let is_whole = self.argc() <= 2;
        let offset = self.whole_or(2, 0)?.max(0);
        let unit = self.unit();
        let text = text.get(unit.byte(&text, offset)..).unwrap_or_default();
        if text.is_empty() {
            return self.return_float(0.0);
        }
        let end = match self.restore(text, Some(entity))? {
            Restored::To(end) => end,
            Restored::Unfinished => return self.return_float(0.0),
            Restored::None => {
                if is_whole {
                    self.warn("parseentitydata: missing opening data\n");
                }
                return self.return_float(0.0);
            }
        };
        let rest = text.get(end..).unwrap_or_default();
        if is_whole && rest.iter().any(|byte| *byte >= b' ') {
            self.warn("parseentitydata: too much data\n");
        }
        let count = unit.count(text.get(..end).unwrap_or(text));
        let count = i32::try_from(count).unwrap_or(i32::MAX);
        self.return_float(int_to_float(offset.saturating_add(count)))
    }

    fn eprint(&mut self) -> Outcome {
        let entity = self.edict(0)?;
        let text = self.saved(entity, PRINTED_ENTITY);
        let heading = format!("Entity {}:\n", entity.index());
        self.print(&[heading.as_bytes(), &text, b"\n"].concat());
        Ok(())
    }

    /// `ED_Print`: an entity as a person reads it (FTEBI-31.2).
    pub(super) fn print_entity(&mut self, entity: EdictNumber) {
        if self.is_free(entity) {
            self.print(b"FREE\n");
            return;
        }
        self.print(format!("\nEDICT {}:\n", entity.index()).as_bytes());
        let mut values = self.values();
        let mut lines = Vec::new();
        for (name, def) in values.fields() {
            let etype = FteType::of(def);
            let value = values.field(entity, def);
            if matches!(&*name, [.., b'_', _]) || value.is_zero(etype) {
                continue;
            }
            let mut line = name;
            line.resize(line.len().max(NAME_COLUMN), b' ');
            line.extend(values.shown(etype, value));
            line.push(b'\n');
            lines.push(line);
        }
        for line in lines {
            self.print(&line);
        }
    }

    /// The end of `PF_objerror`: entity `entity` is shown with `message` and freed, and the
    /// functions that run end (FTEBI-31.1).
    ///
    /// # Errors
    ///
    /// None: the builtin's own work cannot fail.
    pub fn object_error(&mut self, entity: EdictNumber, message: &[u8]) -> Outcome {
        self.print_entity(entity);
        self.print(&[b"Program error: ".as_slice(), message, b"\n"].concat());
        let time = self.engine().clock;
        self.free_entity(entity, time);
        self.abort();
        Ok(())
    }

    /// `coredump`: writes all the program holds to `core.txt` (FTEBI-16.8).
    fn coredump(&mut self) -> Outcome {
        let count = self.context.machine_view().edicts().num_edicts();
        let most = self.engine().fte.numbers.kind().most_programs();
        let general =
            format!("general {{\n\"maxprogs\" \"{most}\"\n\"numentities\" \"{count}\"\n}}\n");
        let mut out = general.into_bytes();
        let first = (
            ProgramNumber::FIRST,
            self.engine().fte.program.clone(),
            self.context.progs().header().crc,
        );
        let added = self.context.machine_view().added_programs();
        let added = added.map(|(number, name, crc)| (number, name.to_owned(), crc));
        let programs: Vec<(ProgramNumber, String, i32)> =
            core::iter::once(first).chain(added).collect();
        for (number, name, crc) in &programs {
            let text =
                format!("progs {number} {{\n\"filename\" \"{name}\"\n\"crc\" \"{crc}\"\n}}\n");
            out.extend(text.bytes());
        }
        out.extend(b"stacktrace {\n");
        let stack = self.context.run_error(ErrorKind::Interrupted).trace;
        let mut shown = None;
        for frame in &stack {
            let number = ProgramNumber::of_function(frame.function);
            if shown.replace(number) != Some(number) {
                let named = programs.iter().find(|(other, _, _)| *other == number);
                let name = named.map_or("", |(_, name, _)| name);
                out.extend(format!("//{number} {name}\n").bytes());
            }
            let (name, file) = (&frame.name, &frame.file);
            out.extend(format!("\t\"{number}:{name}\" //{file}\n\t{{\n").bytes());
            out.extend(self.values().locals_text(frame.function));
            out.extend(b"\t}\n");
        }
        out.extend(b"}\n");
        for (number, _, _) in &programs {
            out.extend(format!("globals {number} {{\n").bytes());
            out.extend(self.values().globals_text(*number));
            out.extend(b"}\n");
        }
        for entity in (0..count).map(EdictNumber::new) {
            if self.is_free(entity) {
                continue;
            }
            out.extend(format!("entity {}", entity.index()).bytes());
            out.extend(self.values().entity_text(entity));
        }
        out.truncate(CORE.saturating_sub(1));
        // FTE does not look at whether the file was written.
        let _written = self.engine().fte.host.system().write(b"core.txt", &out);
        Ok(())
    }
}
