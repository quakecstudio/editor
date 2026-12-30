// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, CSQC_InitFields, CSQC_FindGlobals
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_multi.c, QC_RegisterFieldVar, QC_AddSharedFieldVar
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_edict.c, PR_ReallyLoadProgs

//! A client program, whose fields and globals FTE finds by name.
//!
//! Implements FTEVM-23. A server's program has the system fields first, in id's order. A client
//! program declares its fields in any order, so FTE gives each one a new number when it loads the
//! program: the fields the engine reads come first, at the numbers the engine knows, and the
//! program's own follow. [`FittedProgram`] is the program with that done.

use core::fmt;

use qc_progs::{Def, Format, FteParts, Progs, ProgsFile, WriteError, write};
use qc_types::{DefType, Etype, Slot};

use crate::system::SystemDefs;

#[cfg(test)]
mod tests;

const FLOAT: DefType = DefType::Known(Etype::Float);
const VECTOR: DefType = DefType::Known(Etype::Vector);
const STRING: DefType = DefType::Known(Etype::String);
const ENTITY: DefType = DefType::Known(Etype::Entity);
const FIELD: DefType = DefType::Known(Etype::Field);
const FUNCTION: DefType = DefType::Known(Etype::Function);
/// `ev_integer`.
const INTEGER: DefType = DefType::Unknown(8);

/// The fields that FTE's client gives every entity after id's (FTEVM-23.1): one of `comqcfields`,
/// which id's Quake does not have, then `comextqcfields` and `csqcextfields`.
const CLIENT_FIELDS: &[(&str, DefType)] = &[
    ("lastruntime", FLOAT),
    ("punchangle", VECTOR),
    ("gravity", FLOAT),
    ("hull", FLOAT),
    ("movechain", ENTITY),
    ("chainmoved", FUNCTION),
    ("contentstransition", FUNCTION),
    ("dimension_solid", FLOAT),
    ("dimension_hit", FLOAT),
    ("hitcontentsmaski", INTEGER),
    ("dphitcontentsmask", FLOAT),
    ("scale", FLOAT),
    ("fatness", FLOAT),
    ("alpha", FLOAT),
    ("modelflags", FLOAT),
    ("frame1time", FLOAT),
    ("basebone", FLOAT),
    ("baseframe", FLOAT),
    ("customphysics", FUNCTION),
    ("tag_entity", ENTITY),
    ("tag_index", FLOAT),
    ("skeletonindex", FLOAT),
    ("colormod", VECTOR),
    ("glowmod", VECTOR),
    ("gravitydir", VECTOR),
    ("camera_transform", FUNCTION),
    ("pmove_flags", FLOAT),
    ("geomtype", FLOAT),
    ("friction", FLOAT),
    ("erp", FLOAT),
    ("jointtype", FLOAT),
    ("mass", FLOAT),
    ("bouncefactor", FLOAT),
    ("bouncestop", FLOAT),
    ("damp_linear", FLOAT),
    ("damp_angular", FLOAT),
    ("max_angular", FLOAT),
    ("jointgroup", FLOAT),
    ("idealpitch", FLOAT),
    ("pitch_speed", FLOAT),
    ("drawflags", FLOAT),
    ("abslight", FLOAT),
    ("color", VECTOR),
    ("light_lev", FLOAT),
    ("style", FLOAT),
    ("pflags", FLOAT),
    ("entnum", FLOAT),
    ("frame2", FLOAT),
    ("frame2time", FLOAT),
    ("lerpfrac", FLOAT),
    ("frame3", FLOAT),
    ("frame3time", FLOAT),
    ("lerpfrac3", FLOAT),
    ("frame4", FLOAT),
    ("frame4time", FLOAT),
    ("lerpfrac4", FLOAT),
    ("renderflags", FLOAT),
    ("forceshader", FLOAT),
    ("baseframe2", FLOAT),
    ("baseframe1time", FLOAT),
    ("baseframe2time", FLOAT),
    ("baselerpfrac", FLOAT),
    ("bonecontrol1", FLOAT),
    ("bonecontrol2", FLOAT),
    ("bonecontrol3", FLOAT),
    ("bonecontrol4", FLOAT),
    ("bonecontrol5", FLOAT),
    ("subblendfrac", FLOAT),
    ("subblend2frac", FLOAT),
    ("basesubblendfrac", FLOAT),
    ("basesubblend2frac", FLOAT),
    ("drawmask", FLOAT),
    ("predraw", FUNCTION),
];

/// The globals that FTE's client keeps for a program that has none of the name (FTEVM-23.5).
const CLIENT_GLOBALS: &[(&str, DefType)] = &[
    ("trace_allsolid", FLOAT),
    ("trace_startsolid", FLOAT),
    ("trace_fraction", FLOAT),
    ("trace_inwater", FLOAT),
    ("trace_inopen", FLOAT),
    ("trace_endpos", VECTOR),
    ("trace_plane_normal", VECTOR),
    ("trace_plane_dist", FLOAT),
    ("trace_ent", ENTITY),
    ("clientcommandframe", FLOAT),
    ("input_timelength", FLOAT),
    ("input_angles", VECTOR),
    ("input_movevalues", VECTOR),
    ("input_buttons", FLOAT),
];

/// The names of a vector's parts, after its own.
const PARTS: [&[u8]; 3] = [b"_x", b"_y", b"_z"];

/// Why a client program cannot be loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FitError {
    /// A global names a field that the program does not have (FTEVM-23.4).
    NoSuchField {
        /// The global's name.
        global: Vec<u8>,
        /// The field number it holds.
        field: u32,
    },
    /// The program with its new numbers is too large for its format.
    Write(WriteError),
}

impl fmt::Display for FitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuchField { global, field } => write!(
                f,
                "Global field var with no matching field \"{}\", from offset {field}",
                String::from_utf8_lossy(global)
            ),
            Self::Write(error) => error.fmt(f),
        }
    }
}

impl core::error::Error for FitError {}

impl From<WriteError> for FitError {
    fn from(error: WriteError) -> Self {
        Self::Write(error)
    }
}

/// A client program with its fields at the numbers the engine knows them by (FTEVM-23).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FittedProgram {
    bytes: Vec<u8>,
    warnings: Vec<Vec<u8>>,
}

impl FittedProgram {
    /// Gives the fields of `progs` their new numbers.
    ///
    /// # Errors
    ///
    /// [`FitError`] for a program that no numbers fit.
    pub fn new(progs: &Progs<'_>) -> Result<Self, FitError> {
        let mut fields = Fields::of_the_engine();
        let mut file = progs.to_file();
        fields.start_program();

        let name_of = |def: &Def| progs.string(def.s_name).unwrap_or_default();
        // The vectors come first, so that none of their parts has a number of its own by then.
        let (vectors, others): (Vec<&Def>, Vec<&Def>) = file
            .field_defs
            .iter()
            .partition(|def| def.def_type() == VECTOR);
        for def in vectors.into_iter().chain(others) {
            fields.register(def.def_type(), name_of(def), Some(def.ofs));
        }

        for def in &file.global_defs {
            if def.def_type() != FIELD {
                continue;
            }
            let slot = usize::try_from(def.ofs).unwrap_or(usize::MAX);
            let Some(value) = file.globals.get_mut(slot) else {
                continue;
            };
            let old = value.bits();
            let name = name_of(def);
            let name = name.strip_prefix(b".").unwrap_or(name);
            // The first definition is the null one, which every program starts with.
            let named = file
                .field_defs
                .iter()
                .skip(1)
                .find(|field| name_of(field) == name);
            let new = match named {
                Some(field) => Some(fields.register(field.def_type(), name, Some(old))),
                None => fields.numbered(old),
            };
            match new {
                Some(new) => *value = Slot::from_bits(new),
                // A parameter or a local, which holds no field yet.
                None if old == 0 => {}
                None => match progs.format() {
                    Format::V6 => {}
                    Format::Fte16 | Format::Fte32 | Format::Uhexen2 => {
                        return Err(FitError::NoSuchField {
                            global: name.to_vec(),
                            field: old,
                        });
                    }
                },
            }
        }

        let missing: Vec<(&str, DefType)> = CLIENT_GLOBALS
            .iter()
            .copied()
            .filter(|(name, _)| progs.ed_find_global(name.as_bytes()).is_none())
            .collect();
        for (name, kind) in missing {
            let slots = slots_of(kind);
            let def = Def {
                type_bits: u32::from(kind.number()),
                ofs: number(file.globals.len()),
                s_name: added_name(&mut file.strings, name.as_bytes()),
            };
            file.global_defs.push(def);
            file.globals
                .resize(file.globals.len().saturating_add(slots), Slot::ZERO);
        }

        file.entityfields = i32::try_from(fields.end).unwrap_or(i32::MAX);
        file.field_defs = fields
            .known
            .iter()
            .map(|field| Def {
                type_bits: u32::from(field.kind.number()),
                ofs: field.slot,
                s_name: added_name(&mut file.strings, &field.name),
            })
            .collect();
        Ok(Self {
            bytes: write(&packed(file))?,
            warnings: fields.warnings,
        })
    }

    /// The program's file with the new numbers.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// What FTE prints about the fields (FTEVM-23.3).
    #[must_use]
    pub fn warnings(&self) -> &[Vec<u8>] {
        &self.warnings
    }
}

/// `file` without the tables that point into the file it came from.
fn packed(file: ProgsFile) -> ProgsFile {
    ProgsFile {
        layout: None,
        fte: FteParts {
            ofsfiles: 0,
            ofs_types: 0,
            numtypes: 0,
            ..file.fte
        },
        ..file
    }
}

/// Puts `name` at the end of the string table and gives where it is.
fn added_name(strings: &mut Vec<u8>, name: &[u8]) -> i32 {
    let at = i32::try_from(strings.len()).unwrap_or(i32::MAX);
    strings.extend_from_slice(name);
    strings.push(0);
    at
}

/// `count` as a slot number, the last one there can be when it is past that.
fn number(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// `type_size`: the slots a value of the type `kind` takes.
fn slots_of(kind: DefType) -> usize {
    /// `ev_int64`, `ev_uint64` and `ev_double`.
    const WIDE: core::ops::RangeInclusive<u16> = 10..=12;
    match kind {
        DefType::Known(etype) => etype.slot_count(),
        DefType::Unknown(kind) if WIDE.contains(&kind) => 2,
        DefType::Unknown(_) => 1,
    }
}

/// `fdef_t`: a field, and its number in the program and in the engine.
#[derive(Clone, Debug)]
struct Field {
    name: Vec<u8>,
    kind: DefType,
    /// `progsofs`, its number in the program that is being loaded.
    in_program: Option<u32>,
    /// `ofs`, the slot it has in every entity.
    slot: u32,
}

/// `prinst.field`: the fields every entity has.
#[derive(Clone, Debug, Default)]
struct Fields {
    known: Vec<Field>,
    /// `fields_size`, in slots.
    end: u32,
    warnings: Vec<Vec<u8>>,
}

impl Fields {
    /// `CSQC_InitFields`: id's fields where id has them, then those of FTE's client.
    fn of_the_engine() -> Self {
        let mut fields = Self::default();
        for var in SystemDefs::QUAKE.fields() {
            fields.register(DefType::Known(var.etype), var.name.as_bytes(), None);
        }
        for (name, kind) in CLIENT_FIELDS {
            fields.register(*kind, name.as_bytes(), None);
        }
        fields
    }

    /// `QC_FlushProgsOffsets`: the numbers in the program that was loaded before mean nothing now.
    fn start_program(&mut self) {
        for field in &mut self.known {
            field.in_program = None;
        }
    }

    /// The slot of the field that the program has as number `in_program`.
    fn numbered(&self, in_program: u32) -> Option<u32> {
        self.known
            .iter()
            .find(|field| field.in_program == Some(in_program))
            .map(|field| field.slot)
    }

    /// `QC_RegisterFieldVar`: the slot of the field `name`, which gets one when it has none yet.
    fn register(&mut self, kind: DefType, name: &[u8], in_program: Option<u32>) -> u32 {
        for field in self.known.iter_mut().filter(|field| field.name == name) {
            if field.kind != kind && (field.kind, kind) != (VECTOR, FLOAT) {
                // Hexen II's `message` is a number.
                if (field.kind, kind) != (STRING, FLOAT) || name != b"message" {
                    let name = String::from_utf8_lossy(name);
                    let (was, is) = (field.kind.number(), kind.number());
                    let line = format!("Field type mismatch on \"{name}\". {was} != {is}\n");
                    self.warnings.push(line.into_bytes());
                }
                continue;
            }
            if field.in_program.is_none() {
                field.in_program = in_program;
            }
            return field.slot;
        }

        let slot = in_program
            .and_then(|number| self.shared(number))
            .unwrap_or(self.end);
        self.known.push(Field {
            name: name.to_vec(),
            kind,
            in_program,
            slot,
        });
        self.end = self.end.max(slot.saturating_add(number(slots_of(kind))));

        if kind != VECTOR {
            return slot;
        }
        let mut first = slot;
        for (part, suffix) in (0..).zip(PARTS) {
            let name = [name, suffix].concat();
            let part_slot = match in_program {
                Some(number) => self.register(FLOAT, &name, Some(number.saturating_add(part))),
                None => self.engine_part(name, slot.saturating_add(part)),
            };
            if part == 0 {
                first = part_slot;
            }
        }
        first
    }

    /// A part of one of the engine's vectors, at `slot`.
    fn engine_part(&mut self, name: Vec<u8>, slot: u32) -> u32 {
        self.known.push(Field {
            name,
            kind: FLOAT,
            in_program: None,
            slot,
        });
        slot
    }

    /// The slot that the program's field `in_program` has already, as another field or as a part of a
    /// vector: the program keeps the two in one place.
    fn shared(&self, in_program: u32) -> Option<u32> {
        self.known.iter().find_map(|field| {
            let part = in_program.checked_sub(field.in_program?)?;
            let parts = number(slots_of(field.kind));
            (part < parts).then(|| field.slot.saturating_add(part))
        })
    }
}
