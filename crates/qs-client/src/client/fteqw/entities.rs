// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_ents.c, CLFTE_ReadDelta, CLFTE_ParseBaseline, CLFTE_ParseEntities

//! How a client reads what FTE's server tells it of the entities (FTENET-1).

use core::fmt;
use std::collections::BTreeMap;
use std::error::Error;
use std::rc::Rc;

use qc_edict::EdictNumber;
use qc_vm::convert::double_to_int;
use qs_sim::protocol::fteqw::changes::{
    ADDS_LIGHT, Changes, EFFECT_BITS, ENTITY_GONE, ENTITY_LOW_BITS, Gone, HAS_BASE, HAS_BONES,
    LIGHT_KIND, SIZE_LONG, SIZE_SHORT, TWO_EFFECTS, motion,
};
use qs_sim::protocol::fteqw::{BoneState, EntityState, SolidSize, low_short, signed_short};
use qs_units::Vec3;

use crate::message::Reader;

/// The steps of a short angle in a degree.
const ANGLE_STEPS: f64 = 65536.0 / 360.0;
/// A player's model leans a third of the way that the player looks, and the other way.
const LEAN: f32 = -3.0;

/// Why a message about the entities cannot be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateError {
    /// Parts that FTEQW has no meaning for.
    UnknownParts(u32),
    SolidSize(u8),
    Bones(u8),
    PastTheEnd,
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownParts(parts) => write!(f, "ent update bit {parts:#x}"),
            Self::SolidSize(_) => f.write_str("Solid+Size encoding not known"),
            Self::Bones(_) => f.write_str("unsupported entity delta info"),
            Self::PastTheEnd => f.write_str("msg_badread in packetentities"),
        }
    }
}

impl Error for UpdateError {}

/// `CLFTE_ReadDelta`: reads what is another of an entity.
struct Update<'r, 'm> {
    message: &'r mut Reader<'m>,
    changes: Changes,
}

impl Update<'_, '_> {
    /// A number of an entity whose numbers may be shorts.
    fn wide(&mut self) -> i32 {
        if self.changes.has(Changes::WIDE) {
            self.message.short()
        } else {
            self.message.byte()
        }
    }

    fn read(&mut self, sent: &mut EntityState) -> Result<(), UpdateError> {
        let changes = self.changes;
        if changes.has(Changes::FRAME) {
            sent.frame = low_short(self.wide());
        }
        let [mut x, mut y, mut z] = sent.origin.get();
        if changes.has(Changes::ORIGIN_XY) {
            x = self.message.coord();
            y = self.message.coord();
        }
        if changes.has(Changes::ORIGIN_Z) {
            z = self.message.coord();
        }
        sent.origin = Vec3::new(x, y, z);
        let [pitch, yaw, roll] = &mut sent.angles;
        if changes.has(Changes::ANGLES_XZ) {
            *pitch = self.message.angle();
            *roll = self.message.angle();
        }
        if changes.has(Changes::ANGLES_Y) {
            *yaw = self.message.angle();
        }
        let is_effects = changes.has(Changes::EFFECTS);
        if changes.has(Changes::WIDE_EFFECTS) {
            sent.effects = if is_effects {
                self.message.long().cast_unsigned()
            } else {
                low_short(self.message.short()).into()
            };
        } else if is_effects {
            sent.effects = self.message.byte().cast_unsigned();
        }
        self.read_motion(sent);
        if changes.has(Changes::MODEL) {
            sent.model = low_short(self.wide());
        }
        if changes.has(Changes::SKIN) {
            sent.skin = self.wide().cast_unsigned();
        }
        if changes.has(Changes::COLORMAP) {
            sent.colormap = low_short(self.message.byte());
        }
        if changes.has(Changes::SOLID) {
            sent.solid = self.solid()?;
        }
        self.read_looks(sent)
    }

    fn read_motion(&mut self, sent: &mut EntityState) {
        let changes = self.changes;
        let message = &mut *self.message;
        let parts = if changes.has(Changes::MOTION) {
            message.byte_u8()
        } else {
            0
        };
        let mut short = |part: u8| {
            if parts & part == 0 {
                0
            } else {
                signed_short(message.short())
            }
        };
        sent.movement = [
            short(motion::FORWARD),
            short(motion::SIDE),
            short(motion::UP),
        ];
        if parts & motion::MOVETYPE != 0 {
            sent.movetype = message.byte_u8();
        }
        let mut short = |part: u8| {
            if parts & part == 0 {
                0
            } else {
                signed_short(message.short())
            }
        };
        sent.velocity = [
            short(motion::VELOCITY_XY),
            short(motion::VELOCITY_XY),
            short(motion::VELOCITY_Z),
        ];
        sent.age = if parts & motion::AGE == 0 {
            0
        } else {
            message.byte_u8()
        };
        let is_told = parts & motion::AIM != 0;
        let lean = if changes.has(Changes::MOTION) {
            LEAN
        } else {
            -1.0
        };
        let mut aim = |angle: f32| {
            if is_told {
                signed_short(message.short())
            } else {
                signed_short(double_to_int(f64::from(angle) * ANGLE_STEPS))
            }
        };
        let [pitch, yaw, roll] = sent.angles;
        if changes.has(Changes::ANGLES_XZ) {
            let [to_pitch, _, to_roll] = &mut sent.aim;
            *to_pitch = aim(pitch * lean);
            *to_roll = aim(roll);
        }
        if changes.has(Changes::ANGLES_Y) {
            let [_, to_yaw, _] = &mut sent.aim;
            *to_yaw = aim(yaw);
        }
    }

    fn solid(&mut self) -> Result<SolidSize, UpdateError> {
        match self.message.byte_u8() {
            SIZE_SHORT => Ok(SolidSize::of_short(low_short(self.message.short()))),
            SIZE_LONG => Ok(SolidSize::new(self.message.long().cast_unsigned())),
            code => SolidSize::of_code(code).ok_or(UpdateError::SolidSize(code)),
        }
    }

    fn read_looks(&mut self, sent: &mut EntityState) -> Result<(), UpdateError> {
        let changes = self.changes;
        for (part, value) in [
            (Changes::RENDER_FLAGS, &mut sent.render_flags),
            (Changes::ALPHA, &mut sent.opacity),
            (Changes::SCALE, &mut sent.scale),
        ] {
            if changes.has(part) {
                *value = self.message.byte_u8();
            }
        }
        if changes.has(Changes::BONES) {
            self.read_bones(sent)?;
        }
        let message = &mut *self.message;
        if changes.has(Changes::DRAW_FLAGS) {
            sent.draw_flags = message.byte_u8();
            sent.own_light = if sent.draw_flags & LIGHT_KIND >= ADDS_LIGHT {
                message.byte_u8()
            } else {
                0
            };
        }
        if changes.has(Changes::TAG) {
            sent.tag_entity = message.entity().cast_unsigned();
            // The last tag stands for a portal.
            sent.tag = match message.byte_u8() {
                u8::MAX => u16::MAX,
                tag => tag.into(),
            };
        }
        if changes.has(Changes::LIGHT) {
            sent.light = sent.light.map(|_| low_short(message.short()));
            sent.light_style = message.byte_u8();
            sent.light_flags = message.byte_u8();
        }
        if changes.has(Changes::TRAIL) {
            let trail = low_short(message.short());
            sent.trail_effect = trail & EFFECT_BITS;
            sent.steady_effect = if trail & TWO_EFFECTS == 0 {
                0
            } else {
                low_short(message.short()) & EFFECT_BITS
            };
        }
        if changes.has(Changes::TINT) {
            sent.tint = sent.tint.map(|_| message.byte_u8());
        }
        if changes.has(Changes::GLOW) {
            sent.glow_size = message.byte_u8();
            sent.glow_color = message.byte_u8();
            sent.glow = sent.glow.map(|_| message.byte_u8());
        }
        if changes.has(Changes::FATNESS) {
            sent.fatness = i8::from_le_bytes([message.byte_u8()]);
        }
        if changes.has(Changes::SECOND_MODEL) {
            sent.second_model = low_short(self.wide());
        }
        if changes.has(Changes::GRAVITY) {
            sent.gravity = sent.gravity.map(|_| self.message.byte_u8());
        }
        Ok(())
    }

    fn read_bones(&mut self, sent: &mut EntityState) -> Result<(), UpdateError> {
        let message = &mut *self.message;
        let parts = message.byte_u8();
        sent.bones = if parts & HAS_BONES == 0 {
            Rc::default()
        } else {
            let count = message.byte_u8();
            let bone = |_| BoneState::default().map(|_| signed_short(message.short()));
            (0..count).map(bone).collect()
        };
        (sent.base_bone, sent.base_frame) = if parts & HAS_BASE == 0 {
            (0, 0)
        } else {
            (message.byte_u8(), low_short(message.short()))
        };
        if parts & !(HAS_BONES | HAS_BASE) != 0 {
            return Err(UpdateError::Bones(parts));
        }
        Ok(())
    }
}

impl Reader<'_> {
    /// The number of an entity, and whether it is gone. `None` at the end of the list.
    pub(super) fn delta_entity(&mut self) -> Option<(EdictNumber, Gone)> {
        const LOW: i32 = (1 << ENTITY_LOW_BITS) - 1;
        let first = i32::from(low_short(self.short()));
        let mut number = first & LOW;
        if first & 1 << ENTITY_LOW_BITS != 0 {
            number |= self.byte() << ENTITY_LOW_BITS;
        }
        let gone = if first & ENTITY_GONE == 0 {
            Gone::No
        } else {
            Gone::Yes
        };
        if self.bad() || (number, gone) == (0, Gone::No) {
            return None;
        }
        Some((EdictNumber::new(usize::try_from(number).ok()?), gone))
    }

    /// `CLFTE_ReadDelta`: an entity of which `before` is known.
    fn updated_entity(&mut self, before: Option<&EntityState>) -> Result<EntityState, UpdateError> {
        let mut changes = Changes::default().with_byte(0, self.byte_u8());
        for (part, shift) in Changes::MORE {
            if changes.has(part) {
                changes = changes.with_byte(shift, self.byte_u8());
            }
        }
        if changes.has(Changes::UNUSED) {
            return Err(UpdateError::UnknownParts(changes.unknown()));
        }
        let before = before.filter(|_| !changes.has(Changes::RESET));
        let mut sent = before.cloned().unwrap_or_default();
        Update {
            message: self,
            changes,
        }
        .read(&mut sent)?;
        Ok(sent)
    }

    /// `CLFTE_ParseBaseline`: all of an entity that has no number of its own.
    pub fn whole_entity(&mut self) -> Result<EntityState, UpdateError> {
        self.updated_entity(None)
    }
}

/// The entities as the server's last message has them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct SentEntities {
    /// `cl.gametime`: when they were so, by the server's clock.
    pub time: f32,
    pub entities: BTreeMap<EdictNumber, EntityState>,
    /// `sequence`: which message last said something of each entity.
    updates: BTreeMap<EdictNumber, u32>,
    /// How many messages there have been.
    count: u32,
}

impl SentEntities {
    /// `CLFTE_ParseEntities`: reads what comes after `svcfte_updateentities`.
    pub(super) fn read(&mut self, message: &mut Reader<'_>) -> Result<(), UpdateError> {
        self.time = message.float();
        self.count = self.count.wrapping_add(1);
        while let Some((entity, gone)) = message.delta_entity() {
            match gone {
                Gone::Yes if entity == EdictNumber::WORLD => {
                    self.entities.clear();
                    self.updates.clear();
                }
                Gone::Yes => {
                    self.entities.remove(&entity);
                    self.updates.remove(&entity);
                }
                Gone::No => {
                    let mut sent = message.updated_entity(self.entities.get(&entity))?;
                    sent.entity = entity;
                    self.entities.insert(entity, sent);
                    self.updates.insert(entity, self.count);
                }
            }
        }
        if message.bad() {
            return Err(UpdateError::PastTheEnd);
        }
        Ok(())
    }

    /// The entities that the latest message said something of.
    pub(super) fn told_now(&self) -> impl Iterator<Item = &EntityState> {
        let sent = self.entities.values();
        sent.filter(|sent| self.update_of(sent.entity) == self.count)
    }

    /// What the next message makes of these, which says that the entities are `now` at `time`.
    #[cfg(test)]
    pub(super) fn then(&self, time: f32, now: &[EntityState]) -> Self {
        let mut next = Self {
            time,
            count: self.count.wrapping_add(1),
            ..Self::default()
        };
        for sent in now {
            let same = self.entities.get(&sent.entity) == Some(sent);
            let update = if same {
                self.update_of(sent.entity)
            } else {
                next.count
            };
            next.updates.insert(sent.entity, update);
            next.entities.insert(sent.entity, sent.clone());
        }
        next
    }

    /// The number of the message that last said something of `entity`.
    pub(super) fn update_of(&self, entity: EdictNumber) -> u32 {
        self.updates.get(&entity).copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
