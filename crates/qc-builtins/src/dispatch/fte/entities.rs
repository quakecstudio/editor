// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_findchainflags, PF_findchainfloat, PF_findchain, PF_FindFlags, PF_FindFloat, PF_FindString, PF_FindList, PF_WasFreed, PF_num_for_edict, PF_edict_for_num, PF_findradius, PF_findradius_list, PF_nextent, PF_Spawn, PF_respawnedict, PF_copyentity, PF_entityprotection, PF_touchtriggers
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, ED_Spawned, PF_objerror, PF_Remove, PF_RemoveInstant, PF_h2spawn_temp, PF_setorigin, PF_setsize, PF_setmodel_Internal
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_edict.c, ED_Alloc, ED_Free

//! The builtins that find, make, copy and remove entities (FTEBI-15).

use qc_edict::system::SysField;
use qc_edict::{EdictNumber, Protection};
use qc_progs::Game;
use qc_types::{EntityRef, PROGS_VECTOR_SLOTS, Slot};
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};

use super::{Call, HostCall, Outcome, Triggers};
use crate::dispatch::engine_vars::checked_self;
use crate::dispatch::parms::PARM3;
use crate::error::BuiltinError;
use crate::fte::value::{FieldSlot, FteType, Value};
use crate::fte::{FteError, Function};

/// `FL_FINDABLE_NONSOLID`.
const FL_FINDABLE_NONSOLID: i32 = 0x4000;
const CHAIN_ERROR: FteError = FteError::Refused("PF_FindChain: bad field reference");

const HALF: f64 = 0.5;

/// What a search compares a field with.
enum Wanted {
    /// A field that holds this text. With an empty text, one that holds none too.
    Text(Vec<u8>),
    /// A number whose whole part has one of these bits.
    Flags(i32),
    /// The same number.
    Float(f32),
    /// The same bits.
    Bits(Slot),
}

/// How `findradius` measures where an entity is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Nearness {
    /// To the middle of its box.
    Middle,
    /// To the nearest point of its box.
    Box,
    /// As `findradius_list` does, whose box is not moved to the entity.
    UnplacedBox,
}

impl Call<'_, '_, '_> {
    /// Answers the functions of this module that need no map.
    pub(super) fn entities(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::Findchain => {
                let wanted = self.string(1).map(Wanted::Text);
                self.find_chain(wanted)
            }
            Function::Findchainflags => {
                let wanted = self.whole(1).map(Wanted::Flags);
                self.find_chain(wanted)
            }
            Function::Findchainfloat => {
                let wanted = self.float(1).map(Wanted::Float);
                self.find_chain(wanted)
            }
            Function::FindString => {
                let wanted = self.string(2).map(Wanted::Text);
                self.find_next("PF_FindString: bad field reference", wanted)
            }
            Function::FindFlags => {
                let wanted = self.whole(2).map(Wanted::Flags);
                self.find_next("PF_FindFlags: bad field reference", wanted)
            }
            Function::FindFloat if self.argc() != PARM3 => self.refuse(FteError::Refused(
                "PF_FindFloat (#98): callargc != 3\nDid you mean to set pr_imitatemvdsv to 1?",
            )),
            Function::FindFloat => {
                let wanted = self.int(2).map(|bits| Wanted::Bits(Slot::from_i32(bits)));
                self.find_next("PF_FindFloat: bad field reference", wanted)
            }
            Function::FindList => self.find_list(),
            Function::Findradius => self.findradius(),
            Function::FindradiusList => self.findradius_list(),
            Function::WasFreed => self.wasfreed(),
            Function::NumForEdict => self.num_for_edict(),
            Function::EdictForNum => self.edict_for_num(),
            Function::Spawn | Function::H2spawnTemp => self
                .spawn_entity()
                .and_then(|entity| self.return_entity(entity)),
            Function::Respawnedict => self.respawnedict(),
            Function::Entityprotection => self.entityprotection(),
            Function::Setorigin
            | Function::Setsize
            | Function::Setmodel
            | Function::H2setPuzzleModel => return self.refuse_to_place(function),
            _ => return None,
        })
    }

    /// `RETURN_EDICT`.
    ///
    /// # Errors
    ///
    /// As [`Self::return_float`].
    pub(super) fn return_entity(&mut self, entity: EdictNumber) -> Outcome {
        let value = self.value_of(entity);
        self.return_int(value)
    }

    /// `EDICT_TO_PROG`.
    pub(super) fn value_of(&self, entity: EdictNumber) -> i32 {
        let layout = self.context.machine_view().edicts().layout();
        layout.entity_value(entity).map_or(0, EntityRef::bits)
    }

    /// `ED_ISFREE`.
    #[must_use]
    pub(super) fn is_free(&self, entity: EdictNumber) -> bool {
        self.context.machine_view().edicts().is_free(entity) != Some(false)
    }

    /// The first entity after `start` that is not free.
    pub(super) fn entity_after(&self, start: EdictNumber) -> Option<EdictNumber> {
        let edicts = self.context.machine_view().edicts();
        (start.index().saturating_add(1)..edicts.num_edicts())
            .map(EdictNumber::new)
            .find(|entity| edicts.is_free(*entity) == Some(false))
    }

    /// Slot `slot` of `entity`'s fields, 0 past them.
    pub(super) fn slot(&self, entity: EdictNumber, slot: FieldSlot) -> Slot {
        let edicts = self.context.machine_view().edicts();
        edicts.field(entity, slot.get()).unwrap_or(Slot::ZERO)
    }

    pub(super) fn set_slot(&mut self, entity: EdictNumber, slot: FieldSlot, value: Slot) {
        // A slot past the entity's fields is not written.
        let _written = self
            .context
            .machine()
            .edicts_mut()
            .set_field(entity, slot.get(), value);
    }

    /// Where the field `name` is in an entity, when the program declares it.
    pub(super) fn named_slot(&self, name: &[u8]) -> Option<FieldSlot> {
        let progs = self.context.progs();
        let def = self.context.machine_view().find_field(progs, name)?;
        usize::try_from(def.ofs).ok().map(FieldSlot::new)
    }

    /// `wedict_t.readonly`.
    fn is_protected(&self, entity: EdictNumber) -> bool {
        let machine = self.context.machine_view();
        machine.is_protected(entity, self.context.server())
    }

    /// Where field `field` of the engine's own is in an entity.
    pub(super) fn system_slot(&self, field: SysField) -> Option<FieldSlot> {
        let layout = self.context.machine_view().edicts().layout();
        let slot = layout.system_defs().field_slot(field)?;
        Some(FieldSlot::new(slot))
    }

    fn system_vector(&self, entity: EdictNumber, field: SysField) -> [f32; 3] {
        let Some(first) = self.system_slot(field) else {
            return [0.0; PROGS_VECTOR_SLOTS];
        };
        [0, 1, 2].map(|part| self.slot(entity, first.part(part)).as_f32())
    }

    fn system_float(&self, entity: EdictNumber, field: SysField) -> f32 {
        self.system_slot(field)
            .map_or(0.0, |slot| self.slot(entity, slot).as_f32())
    }

    /// The field that parameter `n` names, `None` for one that an entity has not.
    pub(super) fn field_parm(&mut self, n: u16) -> Result<Option<FieldSlot>, BuiltinError> {
        let value = self.int(n)?;
        let count = self.context.machine_view().edicts().layout().entityfields();
        let slot = usize::try_from(value).ok().filter(|slot| *slot < count);
        Ok(slot.map(FieldSlot::new))
    }

    /// The field that a chain goes through: parameter 2, or the engine's `chain`.
    fn chain_parm(&mut self) -> Result<Option<FieldSlot>, BuiltinError> {
        if self.argc() > 2 {
            self.field_parm(2)
        } else {
            Ok(self.system_slot(SysField::Chain))
        }
    }

    /// Whether `text` is the text of the string `value`.
    pub(super) fn is_text(&mut self, value: i32, text: &[u8]) -> bool {
        let progs = self.context.progs();
        if let Some(found) = self.context.machine_view().string(progs, value) {
            return *found == *text;
        }
        self.text_of(value) == text
    }

    fn matches(&mut self, entity: EdictNumber, field: FieldSlot, wanted: &Wanted) -> bool {
        let slot = self.slot(entity, field);
        match wanted {
            Wanted::Text(text) => self.is_text(slot.as_i32(), text),
            Wanted::Flags(flags) => float_to_int(slot.as_f32()) & flags != 0,
            #[expect(
                clippy::float_cmp,
                reason = "spec FTEBI-15.4: findchainfloat finds the same number"
            )]
            Wanted::Float(number) => slot.as_f32() == *number,
            Wanted::Bits(bits) => slot == *bits,
        }
    }

    /// The entities that a field matches, each linked to the one before through a field
    /// (FTEBI-15.4).
    fn find_chain(&mut self, wanted: Result<Wanted, BuiltinError>) -> Outcome {
        let wanted = wanted?;
        let (Some(field), Some(link)) = (self.field_parm(0)?, self.chain_parm()?) else {
            return self.refuse(CHAIN_ERROR);
        };
        let mut chain = EdictNumber::WORLD;
        let mut at = EdictNumber::WORLD;
        while let Some(entity) = self.entity_after(at) {
            at = entity;
            // A field that holds the null string holds no text to compare.
            let is_unset =
                matches!(wanted, Wanted::Text(_)) && self.slot(entity, field) == Slot::ZERO;
            if is_unset || !self.matches(entity, field, &wanted) {
                continue;
            }
            let before = self.value_of(chain);
            self.set_slot(entity, link, Slot::from_i32(before));
            chain = entity;
        }
        self.return_entity(chain)
    }

    /// The first entity after parameter 0 that field parameter 1 matches (FTEBI-15.3).
    fn find_next(
        &mut self,
        refusal: &'static str,
        wanted: Result<Wanted, BuiltinError>,
    ) -> Outcome {
        let wanted = wanted?;
        let start = self.edict(0)?;
        let Some(field) = self.field_parm(1)? else {
            return self.refuse(FteError::Refused(refusal));
        };
        if matches!(&wanted, Wanted::Text(text) if text.is_empty()) && self.engine.is_developer() {
            self.engine.print("PF_FindString: empty string\n");
        }
        let mut at = start;
        while let Some(entity) = self.entity_after(at) {
            at = entity;
            if self.matches(entity, field, &wanted) {
                return self.return_entity(entity);
            }
        }
        self.return_entity(EdictNumber::WORLD)
    }

    /// Returns `found` as an array that ends in 0, and its length in parameter `count`.
    fn return_list(&mut self, found: &[EdictNumber], count: u16) -> Outcome {
        let mut bytes = Vec::new();
        for entity in found {
            bytes.extend(self.value_of(*entity).to_le_bytes());
        }
        bytes.extend(0_i32.to_le_bytes());
        let length = i32::try_from(found.len()).unwrap_or(i32::MAX);
        self.set_parm(count, Slot::from_i32(length))?;
        let list = self.engine.strings.set_temp(bytes);
        self.return_int(list)
    }

    /// `find_list`: the entities whose field has a value of a type (FTEBI-15.5).
    fn find_list(&mut self) -> Outcome {
        let number = self.int(2)?;
        let etype = u16::try_from(number).map_or(FteType::Other(u16::MAX), FteType::from_number);
        let count = self.context.machine_view().edicts().layout().entityfields();
        let field = self.field_parm(0)?.filter(|field| {
            !matches!(etype, FteType::Other(_)) && field.part(etype.slots()).get() <= count
        });
        let Some(field) = field else {
            self.set_parm(PARM3, Slot::ZERO)?;
            return self.return_int(0);
        };
        let wanted = self.parm_value(1)?;
        let text = match etype {
            FteType::String => self.string(1)?,
            _ => Vec::new(),
        };
        let mut found = Vec::new();
        let mut at = EdictNumber::WORLD;
        while let Some(entity) = self.entity_after(at) {
            at = entity;
            let slots: Vec<Slot> = (0..etype.slots())
                .map(|part| self.slot(entity, field.part(part)))
                .collect();
            let value = Value::new(&slots);
            let is_found = match etype {
                FteType::String => {
                    let string = value.int();
                    string != 0
                        && self.context.machine_view().edicts().protection(entity)
                            != Some(Protection::ReadOnly)
                        && self.is_text(string, &text)
                }
                _ => value.is_same(wanted, etype),
            };
            if is_found {
                found.push(entity);
            }
        }
        self.return_list(&found, PARM3)
    }

    /// The three slots of parameter `n`.
    fn parm_value(&mut self, n: u16) -> Result<Value, BuiltinError> {
        Ok(Value::new(&self.vector(n)?.map(Slot::from_f32)))
    }

    /// The square of how far `entity` is from `place`.
    fn squared_distance(&self, entity: EdictNumber, place: [f32; 3], how: Nearness) -> f32 {
        let [origin, mins, maxs] = [SysField::Origin, SysField::Mins, SysField::Maxs]
            .map(|field| self.system_vector(entity, field));
        let parts = place.into_iter().zip(origin).zip(mins).zip(maxs);
        parts
            .map(|(((place, origin), min), max)| match how {
                Nearness::Middle => {
                    let middle = f64::from(origin) + f64::from(min + max) * HALF;
                    double_to_float(f64::from(place) - middle)
                }
                Nearness::Box => {
                    let from = place - origin;
                    from - bound(min, from, max)
                }
                Nearness::UnplacedBox => place - origin - bound(min, place, max),
            })
            .fold(0.0, |sum, part| sum + part * part)
    }

    /// Whether `findradius` looks at `entity`.
    fn may_be_found(&self, entity: EdictNumber) -> bool {
        self.system_float(entity, SysField::Solid) != 0.0
            || float_to_int(self.system_float(entity, SysField::Flags)) & FL_FINDABLE_NONSOLID != 0
    }

    /// `findradius` (FTEBI-15.6).
    fn findradius(&mut self) -> Outcome {
        let place = self.vector(0)?;
        let radius = self.float(1)?;
        let Some(link) = self.chain_parm()? else {
            return self.refuse(CHAIN_ERROR);
        };
        let finds_all = self.setting("sv_gameplayfix_blowupfallenzombies") != 0;
        let how = if self.setting("sv_gameplayfix_findradiusdistancetobox") == 0 {
            Nearness::Middle
        } else {
            Nearness::Box
        };
        let mut chain = EdictNumber::WORLD;
        let mut at = EdictNumber::WORLD;
        while let Some(entity) = self.entity_after(at) {
            at = entity;
            let is_far = self.squared_distance(entity, place, how) > radius * radius;
            if is_far || !(finds_all || self.may_be_found(entity)) {
                continue;
            }
            let before = self.value_of(chain);
            self.set_slot(entity, link, Slot::from_i32(before));
            chain = entity;
        }
        self.return_entity(chain)
    }

    /// `findradius_list` (FTEBI-15.6).
    fn findradius_list(&mut self) -> Outcome {
        let place = self.vector(0)?;
        let radius = self.float(1)?;
        let mut found = Vec::new();
        let mut at = EdictNumber::WORLD;
        while let Some(entity) = self.entity_after(at) {
            at = entity;
            let [absmin, absmax] =
                [SysField::Absmin, SysField::Absmax].map(|field| self.system_vector(entity, field));
            // Linking makes a box wider, so an entity whose box is empty was never linked.
            let touches =
                place
                    .into_iter()
                    .zip(absmin.into_iter().zip(absmax))
                    .all(|(place, (min, max))| {
                        min < max && min <= place + radius && max >= place - radius
                    });
            let distance = self.squared_distance(entity, place, Nearness::UnplacedBox);
            if touches && self.may_be_found(entity) && distance <= radius * radius {
                found.push(entity);
            }
        }
        self.return_list(&found, 2)
    }

    fn wasfreed(&mut self) -> Outcome {
        let entity = self.edict(0)?;
        let is_free = self.is_free(entity);
        self.return_float(f32::from(u8::from(is_free)))
    }

    fn num_for_edict(&mut self) -> Outcome {
        let entity = self.edict(0)?;
        self.return_float(int_to_float(entity.to_i32().unwrap_or(0)))
    }

    fn edict_for_num(&mut self) -> Outcome {
        let number = self.whole(0)?;
        let count = self.context.machine_view().edicts().num_edicts();
        let entity = usize::try_from(number).ok().filter(|n| *n < count);
        self.return_entity(entity.map_or(EdictNumber::WORLD, EdictNumber::new))
    }

    /// `ED_Alloc` and `ED_Spawned`: a new entity (FTEBI-15.1).
    ///
    /// # Errors
    ///
    /// [`FteError::NoFreeEntity`] when there is no room for one.
    pub(super) fn spawn_entity(&mut self) -> Result<EdictNumber, BuiltinError> {
        let now = self.engine.clock;
        let edicts = self.context.machine().edicts_mut();
        let most = edicts.capacity().get();
        let Some(entity) = edicts.alloc_fteqw(now) else {
            self.engine.print("Running out of edicts\n");
            return Err(FteError::NoFreeEntity { most }.into());
        };
        self.start_entity(entity);
        Ok(entity)
    }

    /// `ED_Spawned`: what a new entity starts with (FTEBI-15.2).
    pub(super) fn start_entity(&mut self, entity: EdictNumber) {
        let (machine, progs) = self.context.program();
        self.engine.fte.versions.start(entity, machine, progs);
    }

    /// `respawn_edict` (FTEBI-15.7).
    fn respawnedict(&mut self) -> Outcome {
        let number = self.whole(0)?;
        let place = usize::try_from(number).ok().map(EdictNumber::new);
        let was_used = place.is_some_and(|entity| {
            let edicts = self.context.machine_view().edicts();
            entity.index() < edicts.num_edicts() && !self.is_free(entity)
        });
        self.set_parm(1, Slot::from_f32(f32::from(u8::from(was_used))))?;
        let edicts = self.context.machine().edicts_mut();
        let most = edicts.capacity().get();
        let Some(entity) = place.and_then(|entity| edicts.alloc_index(entity)) else {
            return Err(FteError::EntityNumber { number, most }.into());
        };
        self.start_entity(entity);
        self.return_entity(entity)
    }

    /// Whether `entity` may be freed. One that may be is ready for it (FTEBI-15.9).
    fn can_free(&mut self, entity: EdictNumber) -> bool {
        let (machine, progs) = self.context.program();
        self.engine.can_free(machine, progs, entity)
    }

    /// Why `function`, which places an entity, leaves the one it is called for as it is
    /// (FTEBI-15.8). `None` when the builtin of the program's own game answers the call.
    fn refuse_to_place(&mut self, function: Function) -> Option<Outcome> {
        let entity = match self.edict(0) {
            Ok(entity) => entity,
            Err(error) => return Some(Err(error)),
        };
        let number = entity.index();
        let is_protected = self.is_protected(entity);
        let is_free = self.is_free(entity);
        let message = match function {
            Function::Setorigin if is_protected => format!("setorigin on entity {number}\n"),
            Function::Setsize if is_free => {
                let message = format!("setsize edict {number} was free\n");
                match self.engine.profile.game() {
                    Game::Hexen2 => {
                        self.engine.print_for_developer(message);
                        return Some(Ok(()));
                    }
                    Game::Quake | Game::QuakeWorld => message,
                }
            }
            Function::Setsize if is_protected => {
                format!("setsize on readonly entity {number}\n")
            }
            Function::Setmodel | Function::H2setPuzzleModel if is_protected => {
                format!("setmodel edict {number} is read-only\n")
            }
            Function::Setmodel | Function::H2setPuzzleModel if is_free => {
                format!("setmodel edict {number} was free\n")
            }
            _ => return None,
        };
        self.engine.print(message);
        Some(Ok(()))
    }

    /// `entityprotection` (FTEBI-15.8).
    fn entityprotection(&mut self) -> Outcome {
        let entity = self.edict(0)?;
        let protection = self.whole(1)?;
        if self.is_free(entity) {
            return self.refuse(FteError::Refused("PF_entityprotection: entity is free"));
        }
        let kind = match protection {
            0 => Some(Protection::Open),
            1 => Some(Protection::ReadOnly),
            _ => None,
        };
        if let Some(kind) = kind {
            self.context.machine().edicts_mut().protect(entity, kind);
        }
        self.return_float(int_to_float(protection))
    }

    /// Copies the fields, and gives the entity they are in now. `None` when a developer saw why
    /// not.
    fn copy_fields(&mut self) -> Result<Option<EdictNumber>, BuiltinError> {
        let from = self.edict(0)?;
        let to = if self.argc() <= 1 {
            self.spawn_entity()?
        } else {
            self.edict(1)?
        };
        let refusal = if self.is_free(from) {
            Some("PF_copyentity: source is free")
        } else if self.is_free(to) {
            Some("PF_copyentity: destination is free")
        } else if self.is_protected(to) {
            Some("PF_copyentity: destination is read-only")
        } else {
            None
        };
        if let Some(refusal) = refusal {
            self.refuse(FteError::Refused(refusal))?;
            return Ok(None);
        }
        self.put_fields(from, to);
        Ok(Some(to))
    }

    /// Gives `to` every field of `from`.
    pub(super) fn put_fields(&mut self, from: EdictNumber, to: EdictNumber) {
        let edicts = self.context.machine().edicts_mut();
        let fields = edicts.fields(from).unwrap_or_default().to_vec();
        for (slot, value) in fields.into_iter().enumerate() {
            self.set_slot(to, FieldSlot::new(slot), value);
        }
    }

    fn place_to_touch(&mut self) -> Result<Option<EdictNumber>, BuiltinError> {
        let entity = if self.argc() > 0 {
            self.edict(0)?
        } else {
            checked_self(self.context)?
        };
        if self.argc() > 1 {
            if self.is_protected(entity) {
                let number = entity.index();
                self.engine
                    .print(format!("setorigin on readonly entity {number}\n"));
                return Ok(None);
            }
            let origin = self.vector(1)?;
            if let Some(first) = self.system_slot(SysField::Origin) {
                for (part, value) in origin.into_iter().enumerate() {
                    self.set_slot(entity, first.part(part), Slot::from_f32(value));
                }
            }
        }
        Ok(Some(entity))
    }
}

impl HostCall<'_, '_, '_> {
    /// Answers the functions of this module that the map has a part in.
    pub(super) fn entities(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::Copyentity => self.copyentity(),
            Function::Touchtriggers => self.touchtriggers(),
            Function::Remove => {
                let now = self.call().engine.clock;
                self.remove(now)
            }
            Function::RemoveInstant => self.remove(0.0),
            Function::Objerror => self.objerror(),
            _ => return None,
        })
    }

    /// `remove` and `removeinstant`: frees parameter 0, which counts as freed at `time`
    /// (FTEBI-15.9).
    fn remove(&mut self, time: f64) -> Outcome {
        let mut call = self.call();
        let entity = call.edict(0)?;
        let was_free = call.is_free(entity);
        self.free(entity, time);
        if was_free {
            self.call()
                .engine
                .print_for_developer("Tried removing free entity at:\n");
        }
        Ok(())
    }

    /// `ED_Free`: takes `entity` out of the map and frees it at `time`, when it may be.
    fn free(&mut self, entity: EdictNumber, time: f64) {
        let mut call = self.call();
        if !call.can_free(entity) {
            return;
        }
        if !call.is_free(entity) {
            call.context.machine().edicts_mut().free(entity, time);
        }
        self.host.unlink(entity);
    }

    /// `objerror` (FTEBI-31.1).
    fn objerror(&mut self) -> Outcome {
        let mut call = self.call();
        let message = call.var_string(0)?;
        let entity = checked_self(call.context)?;
        call.print_entity(entity);
        call.engine
            .print([b"Program error: ".as_slice(), &message, b"\n"].concat());
        let now = call.engine.clock;
        self.free(entity, now);
        self.context.machine().stop_run();
        Ok(())
    }

    /// `copyentity` (FTEBI-15.10).
    fn copyentity(&mut self) -> Outcome {
        let Some(entity) = self.call().copy_fields()? else {
            return Ok(());
        };
        self.host.link(self.context, entity, Triggers::Passed)?;
        self.call().return_entity(entity)
    }

    /// `touchtriggers` (FTEBI-15.11).
    fn touchtriggers(&mut self) -> Outcome {
        if let Some(entity) = self.call().place_to_touch()? {
            self.host.link(self.context, entity, Triggers::Touched)?;
        }
        Ok(())
    }
}

/// `bound`.
fn bound(least: f32, value: f32, most: f32) -> f32 {
    if value >= least {
        if value < most { value } else { most }
    } else {
        least
    }
}
