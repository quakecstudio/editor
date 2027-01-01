// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PR_RegisterFields
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_multi.c, QC_RegisterFieldVar

//! The fields that FTE gives the entities of every program, whether the program declares them or
//! not (FTEBI-16.9). The tables are those of `engine/server/progdefs.h`. A map or a builtin finds
//! such a field by its name, as it finds the program's own.

use std::collections::HashMap;

use qc_edict::system::SystemDefs;
use qc_progs::{Def, Definitions, GameProfile, Progs, ProgsFile, ReadError, ReadOptions, write};
use qc_types::{Etype, NumberType, ValueType};

use crate::server::field_slot;

/// A field of the engine's: its name and its type.
type EngineField = (&'static str, ValueType);

const FLOAT: ValueType = ValueType::Id(Etype::Float);
const VECTOR: ValueType = ValueType::Id(Etype::Vector);
const ENTITY: ValueType = ValueType::Id(Etype::Entity);
const STRING: ValueType = ValueType::Id(Etype::String);
const FUNCTION: ValueType = ValueType::Id(Etype::Function);
const INT: ValueType = ValueType::Number(NumberType::Integer);

/// `comqcfields`: the fields of every game. The one behind `message` has a name of its own, because
/// `message` is a text in Quake and a number in Hexen II.
const COMMON: [EngineField; 76] = [
    ("modelindex", FLOAT),
    ("absmin", VECTOR),
    ("absmax", VECTOR),
    ("ltime", FLOAT),
    ("lastruntime", FLOAT),
    ("movetype", FLOAT),
    ("solid", FLOAT),
    ("origin", VECTOR),
    ("oldorigin", VECTOR),
    ("velocity", VECTOR),
    ("angles", VECTOR),
    ("avelocity", VECTOR),
    ("classname", STRING),
    ("model", STRING),
    ("frame", FLOAT),
    ("skin", FLOAT),
    ("effects", FLOAT),
    ("mins", VECTOR),
    ("maxs", VECTOR),
    ("size", VECTOR),
    ("touch", FUNCTION),
    ("use", FUNCTION),
    ("think", FUNCTION),
    ("blocked", FUNCTION),
    ("nextthink", FLOAT),
    ("groundentity", ENTITY),
    ("health", FLOAT),
    ("frags", FLOAT),
    ("weapon", FLOAT),
    ("weaponmodel", STRING),
    ("weaponframe", FLOAT),
    ("currentammo", FLOAT),
    ("ammo_shells", FLOAT),
    ("ammo_nails", FLOAT),
    ("ammo_rockets", FLOAT),
    ("ammo_cells", FLOAT),
    ("items", FLOAT),
    ("takedamage", FLOAT),
    ("chain", ENTITY),
    ("deadflag", FLOAT),
    ("view_ofs", VECTOR),
    ("button0", FLOAT),
    ("button1", FLOAT),
    ("button2", FLOAT),
    ("impulse", FLOAT),
    ("fixangle", FLOAT),
    ("v_angle", VECTOR),
    ("netname", STRING),
    ("enemy", ENTITY),
    ("flags", FLOAT),
    ("colormap", FLOAT),
    ("team", FLOAT),
    ("max_health", FLOAT),
    ("teleport_time", FLOAT),
    ("armortype", FLOAT),
    ("armorvalue", FLOAT),
    ("waterlevel", FLOAT),
    ("watertype", FLOAT),
    ("ideal_yaw", FLOAT),
    ("yaw_speed", FLOAT),
    ("aiment", ENTITY),
    ("goalentity", ENTITY),
    ("spawnflags", FLOAT),
    ("target", STRING),
    ("targetname", STRING),
    ("dmg_take", FLOAT),
    ("dmg_save", FLOAT),
    ("dmg_inflictor", ENTITY),
    ("owner", ENTITY),
    ("movedir", VECTOR),
    ("_message", STRING),
    ("sounds", FLOAT),
    ("noise", STRING),
    ("noise1", STRING),
    ("noise2", STRING),
    ("noise3", STRING),
];

/// `comextqcfields`: FTE's own fields that a client program has too.
const SHARED: [EngineField; 45] = [
    ("punchangle", VECTOR),
    ("gravity", FLOAT),
    ("hull", FLOAT),
    ("movechain", ENTITY),
    ("chainmoved", FUNCTION),
    ("contentstransition", FUNCTION),
    ("dimension_solid", FLOAT),
    ("dimension_hit", FLOAT),
    ("hitcontentsmaski", INT),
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
];

/// `svextqcfields`: FTE's own fields that only a server's program has.
const SERVER: [EngineField; 30] = [
    ("maxspeed", FLOAT),
    ("view2", ENTITY),
    ("movement", VECTOR),
    ("vw_index", FLOAT),
    ("nodrawtoclient", ENTITY),
    ("drawonlytoclient", ENTITY),
    ("viewmodelforclient", ENTITY),
    ("exteriormodeltoclient", ENTITY),
    ("clientcamera", ENTITY),
    ("glow_size", FLOAT),
    ("glow_color", FLOAT),
    ("glow_trail", FLOAT),
    ("traileffectnum", FLOAT),
    ("emiteffectnum", FLOAT),
    ("dimension_see", FLOAT),
    ("dimension_seen", FLOAT),
    ("dimension_ghost", FLOAT),
    ("dimension_ghost_alpha", FLOAT),
    ("SendEntity", FUNCTION),
    ("SendFlags", FLOAT),
    ("Version", FLOAT),
    ("clientcolors", FLOAT),
    ("viewzoom", FLOAT),
    ("items2", FLOAT),
    ("playerclass", FLOAT),
    ("hasted", FLOAT),
    ("light_level", FLOAT),
    ("pvsflags", FLOAT),
    ("uniquespawnid", FLOAT),
    ("customizeentityforclient", FUNCTION),
];

/// What the names of a vector's three parts have after the vector's own.
const PARTS: [&str; 3] = ["_x", "_y", "_z"];

/// `bytes`, a server's program for `profile`, with the engine's fields that it lacks (FTEBI-16.9),
/// and its fields in the order of FTE's list (FTEBI-16.1). These programs stay as they are:
///
/// - one for an engine that has no fields of its own;
/// - one that cannot be read, which the host refuses when it loads it;
/// - one with no room for more fields in its format.
#[must_use]
pub fn add_engine_fields(bytes: Vec<u8>, profile: GameProfile) -> Vec<u8> {
    if !profile.runs_fte_vm() {
        return bytes;
    }
    let Ok(file) = with_fields(&bytes) else {
        return bytes;
    };
    write(&file).unwrap_or(bytes)
}

/// The fields of a program that are not in the new list yet, by name.
struct Left<'p> {
    fields: Vec<Option<(&'p [u8], Def)>>,
    places: HashMap<&'p [u8], usize>,
}

impl Left<'_> {
    /// Takes the field `name`.
    fn take(&mut self, name: &[u8]) -> Option<Def> {
        let place = *self.places.get(name)?;
        self.fields.get_mut(place)?.take().map(|(_, def)| def)
    }

    /// Moves the vector at `place`, and then its parts, to the end of `list`.
    fn move_vector(&mut self, place: usize, list: &mut Vec<Def>) {
        let Some(field) = self.fields.get_mut(place) else {
            return;
        };
        let is_vector = |field: &mut (&[u8], Def)| ValueType::from(field.1.def_type()) == VECTOR;
        if let Some((name, def)) = field.take_if(is_vector) {
            list.push(def);
            let parts = PARTS.map(|part| [name, part.as_bytes()].concat());
            list.extend(parts.iter().filter_map(|part| self.take(part)));
        }
    }
}

/// Defines the field `name` of type `kind` in `file`, whose first slot is `ofs`.
fn define(file: &mut ProgsFile, name: &str, kind: ValueType, ofs: u32) {
    let s_name = file.add_string(name);
    file.field_defs.push(Def {
        type_bits: u32::from(kind.number()),
        ofs,
        s_name,
    });
}

/// The program `bytes` with the engine's fields first, then its own vectors, then its other fields.
fn with_fields(bytes: &[u8]) -> Result<ProgsFile, ReadError> {
    let progs = Progs::read_with(bytes, ReadOptions::UNCHECKED)?;
    let system = Definitions::of_header_crc(progs.header().crc).map(SystemDefs::of);
    let mut file = progs.to_file();
    // The tables grow, so they no longer lie where the file had them.
    file.layout = None;
    // qcc's first field is none, and every engine passes over it.
    let own = core::mem::take(&mut file.field_defs).into_iter();
    let mut own = own.map(|def| (progs.string(def.s_name).unwrap_or_default(), def));
    file.field_defs.extend(own.next().map(|(_, def)| def));
    let mut left = Left {
        fields: Vec::new(),
        places: HashMap::new(),
    };
    for (place, field) in own.enumerate() {
        left.places.entry(field.0).or_insert(place);
        left.fields.push(Some(field));
    }

    for (name, kind) in COMMON.into_iter().chain(SHARED).chain(SERVER) {
        if let Some(def) = left.take(name.as_bytes()) {
            file.field_defs.push(def);
            if kind == VECTOR {
                let parts = PARTS.map(|part| [name, part].concat());
                let parts = parts.iter().filter_map(|part| left.take(part.as_bytes()));
                file.field_defs.extend(parts);
            }
            continue;
        }
        let declared = system.and_then(|defs| field_slot(defs, name));
        let first = match declared.and_then(|slot| u32::try_from(slot).ok()) {
            Some(slot) => slot,
            None => file.add_field_slots(kind.slot_count()),
        };
        define(&mut file, name, kind, first);
        if kind == VECTOR {
            for (slot, part) in (first..).zip(PARTS) {
                define(&mut file, &[name, part].concat(), FLOAT, slot);
            }
        }
    }
    for place in 0..left.fields.len() {
        left.move_vector(place, &mut file.field_defs);
    }
    let rest = left.fields.into_iter().flatten();
    file.field_defs.extend(rest.map(|(_, def)| def));
    Ok(file)
}

#[cfg(test)]
mod tests;
