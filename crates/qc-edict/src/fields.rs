// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_multi.c, QC_FlushProgsOffsets, QC_RegisterFieldVar, QC_AddSharedFieldVar

//! The fields that every entity has, by name, when a program's own numbers of them mean nothing to
//! another program (FTEVM-24.4).

use core::fmt;

use qc_progs::{Def, Format, Progs};
use qc_types::{DefType, Etype, Slot};

const FLOAT: DefType = DefType::Known(Etype::Float);
const VECTOR: DefType = DefType::Known(Etype::Vector);
const STRING: DefType = DefType::Known(Etype::String);
const FIELD: DefType = DefType::Known(Etype::Field);

/// The names of a vector's parts, after its own.
const PARTS: [&[u8]; 3] = [b"_x", b"_y", b"_z"];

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

/// A global of a program names a field that the program does not have (FTEVM-24.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoSuchField {
    /// The global's name.
    pub global: Vec<u8>,
    /// The field number it holds.
    pub field: u32,
}

impl fmt::Display for NoSuchField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Global field var with no matching field \"{}\", from offset {}",
            String::from_utf8_lossy(&self.global),
            self.field
        )
    }
}

impl core::error::Error for NoSuchField {}

/// `prinst.field`: the fields every entity has, from the engine and from each program that has been
/// loaded.
#[derive(Clone, Debug, Default)]
pub struct Fields {
    known: Vec<Field>,
    /// `fields_size`, in slots.
    end: u32,
    warnings: Vec<Vec<u8>>,
}

impl Fields {
    /// The fields of a program that runs, which has its own at the slots that the entities have them
    /// at, and those that `added` programs gave the entities since.
    pub fn of_program<'n>(
        progs: &Progs<'_>,
        added: impl IntoIterator<Item = (&'n [u8], Def)>,
    ) -> Self {
        let mut fields = Self::default();
        for def in progs.field_defs().iter() {
            fields.know(progs.string(def.s_name).unwrap_or_default(), &def);
        }
        for (name, def) in added {
            fields.know(name, &def);
        }
        let end = u32::try_from(progs.header().entityfields).unwrap_or(0);
        fields.end = fields.end.max(end);
        fields
    }

    /// The field `name`, which is where `def` says.
    fn know(&mut self, name: &[u8], def: &Def) {
        let end = def.ofs.saturating_add(number(slots_of(def.def_type())));
        self.end = self.end.max(end);
        self.known.push(Field {
            name: name.to_vec(),
            kind: def.def_type(),
            in_program: None,
            slot: def.ofs,
        });
    }

    /// One past the last slot of an entity's fields.
    #[must_use]
    pub const fn end(&self) -> u32 {
        self.end
    }

    /// Each field's name, type and slot, the first known first.
    pub fn iter(&self) -> impl Iterator<Item = (&[u8], DefType, u32)> {
        let known = self.known.iter();
        known.map(|field| (&*field.name, field.kind, field.slot))
    }

    /// What FTE prints about the fields (FTEVM-24.9).
    pub fn take_warnings(&mut self) -> Vec<Vec<u8>> {
        core::mem::take(&mut self.warnings)
    }

    /// Gives each field of `progs` the slot of the one of that name, or a new one, and changes
    /// `globals`, the program's own, to name the slots (FTEVM-24.4).
    ///
    /// # Errors
    ///
    /// [`NoSuchField`] for a global that names no field.
    pub fn fit(&mut self, progs: &Progs<'_>, globals: &mut [Slot]) -> Result<(), NoSuchField> {
        self.start_program();
        let field_defs: Vec<Def> = progs.field_defs().iter().collect();
        let name_of = |def: &Def| progs.string(def.s_name).unwrap_or_default();
        // The vectors come first, so that none of their parts has a number of its own by then.
        let (vectors, others): (Vec<&Def>, Vec<&Def>) =
            field_defs.iter().partition(|def| def.def_type() == VECTOR);
        for def in vectors.into_iter().chain(others) {
            self.register(def.def_type(), name_of(def), def.ofs);
        }

        for def in progs.global_defs().iter() {
            if def.def_type() != FIELD {
                continue;
            }
            let slot = usize::try_from(def.ofs).unwrap_or(usize::MAX);
            let Some(value) = globals.get_mut(slot) else {
                continue;
            };
            let old = value.bits();
            let name = name_of(&def);
            let name = name.strip_prefix(b".").unwrap_or(name);
            // The first definition is the null one, which every program starts with.
            let named = field_defs
                .iter()
                .skip(1)
                .find(|field| name_of(field) == name);
            let new = match named {
                Some(field) => Some(self.register(field.def_type(), name, old)),
                None => self.numbered(old),
            };
            match new {
                Some(new) => *value = Slot::from_bits(new),
                // A parameter or a local, which holds no field yet.
                None if old == 0 => {}
                None => match progs.format() {
                    Format::V6 => {}
                    Format::Fte16 | Format::Fte32 | Format::Uhexen2 => {
                        return Err(NoSuchField {
                            global: name.to_vec(),
                            field: old,
                        });
                    }
                },
            }
        }
        Ok(())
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
    fn register(&mut self, kind: DefType, name: &[u8], in_program: u32) -> u32 {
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
                field.in_program = Some(in_program);
            }
            return field.slot;
        }

        let slot = self.shared(in_program).unwrap_or(self.end);
        self.known.push(Field {
            name: name.to_vec(),
            kind,
            in_program: Some(in_program),
            slot,
        });
        self.end = self.end.max(slot.saturating_add(number(slots_of(kind))));

        if kind != VECTOR {
            return slot;
        }
        let mut first = slot;
        for (part, suffix) in (0..).zip(PARTS) {
            let part_slot = self.register(
                FLOAT,
                &[name, suffix].concat(),
                in_program.saturating_add(part),
            );
            if part == 0 {
                first = part_slot;
            }
        }
        first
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

#[cfg(test)]
mod tests;
