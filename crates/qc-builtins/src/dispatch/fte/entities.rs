// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_findchainflags, PF_findchainfloat, PF_findchain, PF_FindFlags, PF_FindFloat, PF_FindString, PF_FindList, PF_WasFreed, PF_num_for_edict, PF_edict_for_num, PF_findradius, PF_findradius_list, PF_nextent, PF_Spawn, PF_respawnedict, PF_copyentity, PF_entityprotection, PF_touchtriggers
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, ED_Spawned, ED_CanFree, PF_Remove, PF_RemoveInstant, PF_h2spawn_temp
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_edict.c, ED_Alloc, ED_Free

//! The builtins that find, make, copy and remove entities (FTEBI-15).

use qc_edict::system::SysField;
use qc_edict::{EdictNumber, Protection};
use qc_progs::Game;
use qc_types::{EntityRef, PROGS_VECTOR_SLOTS, Slot};
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};

use super::{Call, Outcome, Triggers, to_run_error};
use crate::dispatch::parms::PARM3;
use crate::error::BuiltinError;
use crate::fte::value::{FieldSlot, FteType, Value};
use crate::fte::{Fault, FteError, Function};

/// `FL_FINDABLE_NONSOLID`.
const FL_FINDABLE_NONSOLID: i32 = 0x4000;
/// `dimension_default`, when the program has no global of that name.
const DIMENSION_DEFAULT: f32 = 255.0;
/// `SCALE_ORIGIN_ORIGIN`: what `drawflags` starts at but in Hexen II.
const SCALE_ORIGIN_ORIGIN: f32 = 96.0;
/// What the engine puts in `nextthink` of an entity it frees.
const FREED_NEXTTHINK: f32 = -1.0;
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
    /// Answers the functions of this module that run nothing of the program's.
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
            Function::FindFloat if self.argc() != PARM3 => self.fault(FteError::Refused(
                "PF_FindFloat (#98): callargc != 3\nDid you mean to set pr_imitatemvdsv to 1?",
            )),
            Function::FindFloat => {
                let wanted = self.int(2).map(|bits| Wanted::Bits(Slot::from_i32(bits)));
                self.find_next("PF_FindFloat: bad field reference", wanted)
            }
            Function::FindList => self.find_list(),
            Function::Findradius => self.findradius(),
            Function::FindradiusList => self.findradius_list(),
            Function::Nextent => self.nextent(),
            Function::WasFreed => self.wasfreed(),
            Function::NumForEdict => self.num_for_edict(),
            Function::EdictForNum => self.edict_for_num(),
            Function::Spawn | Function::H2spawnTemp => self
                .spawn_entity()
                .and_then(|entity| self.return_entity(entity)),
            Function::Respawnedict => self.respawnedict(),
            Function::Remove => {
                let now = self.engine().clock;
                self.remove(now)
            }
            Function::RemoveInstant => self.remove(0.0),
            Function::Entityprotection => self.entityprotection(),
            _ => return None,
        })
    }

    /// Answers the functions of this module that link an entity, which may run the program's.
    pub(super) fn linking(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Copyentity => self.copyentity(),
            Function::Touchtriggers => self.touchtriggers(),
            _ => return None,
        })
    }

    /// `RETURN_EDICT`.
    pub(super) fn return_entity(&mut self, entity: EdictNumber) -> Outcome {
        let value = self.value_of(entity);
        self.return_int(value)
    }

    /// `EDICT_TO_PROG`.
    pub(super) fn value_of(&self, entity: EdictNumber) -> i32 {
        let layout = self.context.machine_view().edicts().layout();
        layout.entity_value(entity).map_or(0, EntityRef::bits)
    }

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

    /// Sets the field `name` when the program declares it.
    pub(super) fn set_named(&mut self, entity: EdictNumber, name: &str, value: Slot) {
        if let Some(slot) = self.named_slot(name.as_bytes()) {
            self.set_slot(entity, slot, value);
        }
    }

    /// The field that parameter `n` names, `None` for one that an entity has not.
    fn field_parm(&mut self, n: u16) -> Result<Option<FieldSlot>, BuiltinError> {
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
    fn is_text(&mut self, value: i32, text: &[u8]) -> bool {
        let progs = self.context.progs();
        if let Some(found) = self.context.machine_view().string(progs, value) {
            return *found == *text;
        }
        if let Some(found) = self.host.engine_string(value) {
            return found == text;
        }
        self.text_of(value) == text
    }

    fn matches(&mut self, entity: EdictNumber, field: FieldSlot, wanted: &Wanted) -> bool {
        let slot = self.slot(entity, field);
        match wanted {
            Wanted::Text(text) if slot == Slot::ZERO => text.is_empty(),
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
            return self.fault(CHAIN_ERROR);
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
            return self.fault(FteError::Refused(refusal));
        };
        if matches!(&wanted, Wanted::Text(text) if text.is_empty())
            && float_to_int(self.setting("developer")) != 0
        {
            self.warn("PF_FindString: empty string\n");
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
        let list = self.engine().strings.set_temp(bytes);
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
            return self.fault(CHAIN_ERROR);
        };
        let finds_all = self.setting("sv_gameplayfix_blowupfallenzombies") != 0.0;
        let how = if self.setting("sv_gameplayfix_findradiusdistancetobox") == 0.0 {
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
            let touches = place
                .into_iter()
                .zip(absmin.into_iter().zip(absmax))
                .all(|(place, (min, max))| min <= place + radius && max >= place - radius);
            let distance = self.squared_distance(entity, place, Nearness::UnplacedBox);
            if touches && self.may_be_found(entity) && distance <= radius * radius {
                found.push(entity);
            }
        }
        self.return_list(&found, 2)
    }

    fn nextent(&mut self) -> Outcome {
        let start = self.edict(0)?;
        let next = self.entity_after(start);
        self.return_entity(next.unwrap_or(EdictNumber::WORLD))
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
    pub(super) fn spawn_entity(&mut self) -> Result<EdictNumber, BuiltinError> {
        let now = self.engine().clock;
        let edicts = self.context.machine().edicts_mut();
        let most = edicts.capacity().get();
        let Some(entity) = edicts.alloc_fteqw(now) else {
            self.warn("Running out of edicts\n");
            return Err(BuiltinError::Fte(Fault::Abort(FteError::NoFreeEntity {
                most,
            })));
        };
        self.start_entity(entity);
        Ok(entity)
    }

    /// `ED_Spawned`: what a new entity starts with (FTEBI-15.2).
    pub(super) fn start_entity(&mut self, entity: EdictNumber) {
        let dimension = self
            .context
            .progs()
            .ed_find_global(b"dimension_default")
            .and_then(|def| i32::try_from(def.ofs).ok())
            .and_then(|slot| self.context.machine_view().global(slot).ok())
            .unwrap_or(Slot::from_f32(DIMENSION_DEFAULT));
        for name in [
            "dimension_see",
            "dimension_seen",
            "dimension_solid",
            "dimension_hit",
        ] {
            self.set_named(entity, name, dimension);
        }
        match self.context.machine_view().edicts().layout().game() {
            Game::Quake | Game::QuakeWorld => {
                self.set_named(entity, "drawflags", Slot::from_f32(SCALE_ORIGIN_ORIGIN));
            }
            Game::Hexen2 => {}
        }
        let version = self.engine().fte.versions.of(entity);
        for name in ["Version", "uniquespawnid"] {
            self.set_named(entity, name, Slot::from_f32(int_to_float(version)));
        }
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
            return Err(BuiltinError::Fte(Fault::Abort(FteError::EntityNumber {
                number,
                most,
            })));
        };
        self.start_entity(entity);
        self.return_entity(entity)
    }

    /// `ED_CanFree`: whether `entity` may be freed. One that may be is ready for it
    /// (FTEBI-15.9).
    fn can_free(&mut self, entity: EdictNumber) -> bool {
        let edicts = self.context.machine_view().edicts();
        if entity == EdictNumber::WORLD {
            if self.setting("developer") != 0.0 {
                self.warn("cannot free world entity\n");
            }
            return false;
        }
        if entity.index() <= edicts.client_slots() {
            self.warn("cannot free player entities\n");
            return false;
        }
        let game = edicts.layout().game();
        self.host.unlink(entity);
        for field in [
            SysField::Model,
            SysField::Takedamage,
            SysField::Modelindex,
            SysField::Colormap,
            SysField::Skin,
            SysField::Frame,
            SysField::Solid,
        ] {
            if let Some(slot) = self.system_slot(field) {
                self.set_slot(entity, slot, Slot::ZERO);
            }
        }
        for field in [SysField::Origin, SysField::Angles] {
            let first = self.system_slot(field);
            for part in 0..PROGS_VECTOR_SLOTS {
                if let Some(slot) = first.map(|first| first.part(part)) {
                    self.set_slot(entity, slot, Slot::ZERO);
                }
            }
        }
        if let Some(slot) = self.system_slot(SysField::Nextthink) {
            self.set_slot(entity, slot, Slot::from_f32(FREED_NEXTTHINK));
        }
        match game {
            Game::QuakeWorld => {
                if let Some(slot) = self.system_slot(SysField::Classname) {
                    self.set_slot(entity, slot, Slot::ZERO);
                }
            }
            Game::Quake | Game::Hexen2 => {}
        }
        for name in ["pvsflags", "SendEntity"] {
            self.set_named(entity, name, Slot::ZERO);
        }
        self.engine().fte.versions.next(entity);
        true
    }

    /// `remove` and `removeinstant`: frees parameter 0, which counts as freed at `time`
    /// (FTEBI-15.9).
    fn remove(&mut self, time: f64) -> Outcome {
        let entity = self.edict(0)?;
        let was_free = self.is_free(entity);
        let is_ready = self.can_free(entity);
        if was_free {
            if self.setting("developer") != 0.0 {
                self.print(b"Tried removing free entity at:\n");
            }
        } else if is_ready {
            self.context.machine().edicts_mut().free(entity, time);
        }
        Ok(())
    }

    /// `entityprotection` (FTEBI-15.8).
    fn entityprotection(&mut self) -> Outcome {
        let entity = self.edict(0)?;
        let protection = self.whole(1)?;
        if self.is_free(entity) {
            return self.fault(FteError::Refused("PF_entityprotection: entity is free"));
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

    /// `e->readonly`.
    pub fn is_read_only(&self, entity: EdictNumber) -> bool {
        match self.context.machine_view().edicts().protection(entity) {
            Some(Protection::ReadOnly) => true,
            Some(Protection::Open) => false,
            None => {
                entity == EdictNumber::WORLD && self.context.server() == qc_vm::ServerState::Active
            }
        }
    }

    /// `copyentity` (FTEBI-15.10).
    fn copyentity(&mut self) -> Result<(), RunError> {
        let done = self.copy_fields();
        let Some(entity) = self.ended(done)? else {
            return Ok(());
        };
        self.host.link(self.context, entity, Triggers::Passed)?;
        let done = self.return_entity(entity);
        self.ended(done)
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
        } else if self.is_read_only(to) {
            Some("PF_copyentity: destination is read-only")
        } else {
            None
        };
        if let Some(refusal) = refusal {
            self.fault(FteError::Refused(refusal))?;
            return Ok(None);
        }
        let edicts = self.context.machine().edicts_mut();
        let fields = edicts.fields(from).unwrap_or_default().to_vec();
        for (slot, value) in fields.into_iter().enumerate() {
            self.set_slot(to, FieldSlot::new(slot), value);
        }
        Ok(Some(to))
    }

    /// `touchtriggers` (FTEBI-15.11).
    fn touchtriggers(&mut self) -> Result<(), RunError> {
        let placed = self.place_to_touch();
        match self.ended(placed)? {
            Some(entity) => self.host.link(self.context, entity, Triggers::Touched),
            None => Ok(()),
        }
    }

    fn place_to_touch(&mut self) -> Result<Option<EdictNumber>, BuiltinError> {
        let entity = if self.argc() > 0 {
            self.edict(0)?
        } else {
            self.self_entity()
        };
        if self.argc() > 1 {
            if self.is_read_only(entity) {
                let number = entity.index();
                self.print(format!("setorigin on readonly entity {number}\n").as_bytes());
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

    /// The error of a builtin as one of the program's run.
    pub(super) fn ended<T>(&self, done: Result<T, BuiltinError>) -> Result<T, RunError> {
        done.map_err(|error| to_run_error(self.context, error))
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
