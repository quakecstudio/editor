// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, CSQC_InitFields
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_multi.c, QC_FlushProgsOffsets, QC_RegisterFieldVar, QC_AddSharedFieldVar

//! The fields that every entity has, by name, when a program's own numbers of them mean nothing to
//! the engine or to another program.
//!
//! Implements FTEVM-23.1 to FTEVM-23.4 and FTEVM-24.4.

use qc_progs::{Def, Format, Progs};
use qc_types::{DefType, Etype, Slot};

use crate::fitted::FitError;
use crate::system::SystemDefs;

pub(crate) const FLOAT: DefType = DefType::Known(Etype::Float);
pub(crate) const VECTOR: DefType = DefType::Known(Etype::Vector);
pub(crate) const STRING: DefType = DefType::Known(Etype::String);
pub(crate) const FIELD: DefType = DefType::Known(Etype::Field);

/// The names of a vector's parts, after its own.
const PARTS: [&[u8]; 3] = [b"_x", b"_y", b"_z"];

/// `count` as a slot number, the last one there can be when it is past that.
pub(crate) fn number(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// `type_size`: the slots a value of the type `kind` takes.
pub(crate) fn slots_of(kind: DefType) -> usize {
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

impl Field {
    /// Whether this is a part of one of the vectors among `fields`.
    fn is_part_of_any(&self, fields: &[Self]) -> bool {
        fields.iter().any(|field| {
            let suffix = self.name.strip_prefix(&*field.name);
            let is_part = suffix.is_some_and(|suffix| PARTS.contains(&suffix));
            field.kind == VECTOR && is_part
        })
    }
}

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
    /// `CSQC_InitFields`: id's fields where id has them, then those of `after_ids`.
    pub(crate) fn of_the_engine(after_ids: &[(&str, DefType)]) -> Self {
        let mut fields = Self::default();
        for var in SystemDefs::QUAKE.fields() {
            fields.register(DefType::Known(var.etype), var.name.as_bytes(), None);
        }
        for (name, kind) in after_ids {
            fields.register(*kind, name.as_bytes(), None);
        }
        fields
    }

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

    /// What FTE prints about the fields (FTEVM-23.3).
    pub fn take_warnings(&mut self) -> Vec<Vec<u8>> {
        core::mem::take(&mut self.warnings)
    }

    /// Gives each field of `progs` the slot of the one of that name, or a new one, and changes
    /// `globals`, the program's own, to name the slots (FTEVM-23.2 to FTEVM-23.4).
    ///
    /// # Errors
    ///
    /// [`FitError::NoSuchField`] for a global that names no field.
    pub fn fit(&mut self, progs: &Progs<'_>, globals: &mut [Slot]) -> Result<(), FitError> {
        self.start_program();
        let field_defs: Vec<Def> = progs.field_defs().iter().collect();
        let name_of = |def: &Def| progs.string(def.s_name).unwrap_or_default();
        // The vectors come first, so that none of their parts has a number of its own by then.
        let (vectors, others): (Vec<&Def>, Vec<&Def>) =
            field_defs.iter().partition(|def| def.def_type() == VECTOR);
        for def in vectors.into_iter().chain(others) {
            self.register(def.def_type(), name_of(def), Some(def.ofs));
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
                Some(field) => Some(self.register(field.def_type(), name, Some(old))),
                None => self.numbered(old),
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
        Ok(())
    }

    /// Forgets the engine's fields that `progs`, which was fitted last, does not declare, but for
    /// those of `engines`, which come after the program's own (FTEVM-23.6).
    pub(crate) fn keep_programs(&mut self, progs: &Progs<'_>, engines: &[(&str, DefType)]) {
        let field_defs: Vec<Def> = progs.field_defs().iter().collect();
        let (vectors, others): (Vec<&Def>, Vec<&Def>) =
            field_defs.iter().partition(|def| def.def_type() == VECTOR);
        let named = |def: &Def| progs.string(def.s_name).unwrap_or_default().to_vec();
        let mut order: Vec<Vec<u8>> = Vec::new();
        for vector in vectors {
            order.push(named(vector));
            order.extend(PARTS.map(|part| [&*named(vector), part].concat()));
        }
        order.extend(others.into_iter().map(named));

        let (mut kept, dropped): (Vec<Field>, Vec<Field>) = core::mem::take(&mut self.known)
            .into_iter()
            .partition(|field| field.in_program.is_some());
        // The parts of the engine's vectors that the program declares go with them.
        let (parts, dropped): (Vec<Field>, Vec<Field>) = dropped
            .into_iter()
            .partition(|part| part.is_part_of_any(&kept));
        kept.extend(parts);
        kept.sort_by_key(|field| order.iter().position(|name| *name == field.name));
        self.known = kept;
        // What the types of the engine's fields are is nothing to the program.
        self.warnings.clear();
        for (name, kind) in engines {
            let has = |field: &Field| field.name == name.as_bytes() && field.kind == *kind;
            if self.known.iter().any(has) {
                continue;
            }
            let of_engine = dropped.iter().skip_while(|field| !has(field));
            let count = if *kind == VECTOR {
                PARTS.len().saturating_add(1)
            } else {
                1
            };
            let of_engine: Vec<Field> = of_engine.take(count).cloned().collect();
            if of_engine.is_empty() {
                self.register(*kind, name.as_bytes(), None);
            } else {
                self.known.extend(of_engine);
            }
        }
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
