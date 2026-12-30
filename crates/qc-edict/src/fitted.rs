// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, CSQC_InitFields, CSQC_FindGlobals
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_menu.c, MP_Init
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_edict.c, PR_ReallyLoadProgs

//! A client or menu program, whose fields and globals FTE finds by name.
//!
//! Implements FTEVM-23. A server's program has the system fields first, in id's order. A client
//! program declares its fields in any order, so FTE gives each one a new number when it loads the
//! program: the fields the engine reads come first, at the numbers the engine knows, and the
//! program's own follow. [`FittedProgram`] is the program with that done.

use core::fmt;

use qc_progs::{Def, FteParts, Progs, ProgsFile, WriteError, write};
use qc_types::{DefType, Etype, Slot};

use crate::fields::{FLOAT, Fields, STRING, VECTOR, number, slots_of};

#[cfg(test)]
mod tests;

const ENTITY: DefType = DefType::Known(Etype::Entity);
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

/// The fields that FTE gives every entity of a menu program (FTEVM-23.6).
const MENU_FIELDS: &[(&str, DefType)] =
    &[("model", STRING), ("origin", VECTOR), ("skinobject", FLOAT)];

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
        let mut file = progs.to_file();
        let mut fields = Fields::of_the_engine(CLIENT_FIELDS);
        fields.fit(progs, &mut file.globals)?;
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

        Self::with_fields(file, &mut fields)
    }

    /// The same for a menu program, whose entities have few of the engine's fields (FTEVM-23.6).
    ///
    /// # Errors
    ///
    /// [`FitError`] for a program that no numbers fit.
    pub fn for_menu(progs: &Progs<'_>) -> Result<Self, FitError> {
        let mut file = progs.to_file();
        let mut fields = Fields::of_the_engine(&[]);
        fields.fit(progs, &mut file.globals)?;
        fields.keep_programs(progs, MENU_FIELDS);
        Self::with_fields(file, &mut fields)
    }

    /// The program in `file` with `fields` for its own.
    fn with_fields(mut file: ProgsFile, fields: &mut Fields) -> Result<Self, FitError> {
        file.entityfields = i32::try_from(fields.end()).unwrap_or(i32::MAX);
        file.field_defs = fields
            .iter()
            .map(|(name, kind, slot)| Def {
                type_bits: u32::from(kind.number()),
                ofs: slot,
                s_name: added_name(&mut file.strings, name),
            })
            .collect();
        Ok(Self {
            bytes: write(&packed(file))?,
            warnings: fields.take_warnings(),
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
