// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_ents.c, SV_EmitDeltaEntIndex, SVFTE_DeltaPredCalcBits, SVFTE_DeltaCalcBits, SVFTE_WriteUpdate, SVFTE_EmitBaseline, SVFTE_EmitPacketEntities

//! How FTE's server tells a client what of each entity has changed since the last message (FTENET-1).

use std::collections::BTreeMap;

use qc_edict::EdictNumber;

use crate::messages::Message;
use crate::protocol::fteqw::changes::{
    ADDS_LIGHT, Changes, EFFECT_BITS, ENTITY_GONE, ENTITY_LOW_BITS, Gone, HAS_BASE, HAS_BONES,
    LIGHT_KIND, SIZE_LONG, SIZE_SHORT, TWO_EFFECTS, motion,
};
use crate::protocol::fteqw::{EntityState, SVC_UPDATE_ENTITIES, SolidSize};

const LOW_BYTE: u32 = 0xff;
const LOW_SHORT: u32 = 0xffff;

/// Whose entities a server's message is about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Viewer {
    /// The client's own player.
    pub own: Option<EdictNumber>,
    /// The player whom the client follows.
    pub followed: Option<EdictNumber>,
}

impl EntityState {
    /// `SVFTE_DeltaPredCalcBits`: what of its movement is not 0.
    const fn motion(&self) -> u8 {
        let [forward, side, up] = self.movement;
        let [x, y, z] = self.velocity;
        let mut parts = 0;
        if forward != 0 {
            parts |= motion::FORWARD;
        }
        if side != 0 {
            parts |= motion::SIDE;
        }
        if up != 0 {
            parts |= motion::UP;
        }
        if x != 0 || y != 0 {
            parts |= motion::VELOCITY_XY;
        }
        if z != 0 {
            parts |= motion::VELOCITY_Z;
        }
        if self.age != 0 {
            parts |= motion::AGE;
        }
        parts
    }

    /// `SVFTE_DeltaCalcBits`: what is another than in `before`, for the client whose player is
    /// `own`.
    fn changes(&self, before: &Self, own: Option<EdictNumber>) -> Changes {
        let mut changes = Changes::default();
        if self.movetype != before.movetype {
            changes |= Changes::MOTION | Changes::MOVETYPE;
        }
        if self.movetype != 0 {
            if self.motion() != 0 {
                changes |= Changes::MOTION;
            }
            let moved = before.velocity.iter().any(|part| *part != 0);
            if changes.has(Changes::MOTION) && moved {
                changes |= Changes::ORIGIN_XY | Changes::ORIGIN_Z;
                if own != Some(self.entity) {
                    changes |= Changes::ANGLES_XZ | Changes::ANGLES_Y;
                }
            }
        }
        let ([x, y, z], [old_x, old_y, old_z]) = (self.origin.get(), before.origin.get());
        let ([pitch, yaw, roll], [old_pitch, old_yaw, old_roll]) = (self.angles, before.angles);
        let differ = |a: f32, b: f32| a.total_cmp(&b).is_ne() && a - b != 0.0;
        let light = |sent: &Self| (sent.light, sent.light_style, sent.light_flags);
        let glow = |sent: &Self| (sent.glow, sent.glow_size, sent.glow_color);
        changes
            | Changes::of(&[
                (differ(x, old_x) || differ(y, old_y), Changes::ORIGIN_XY),
                (differ(z, old_z), Changes::ORIGIN_Z),
                (
                    differ(pitch, old_pitch) || differ(roll, old_roll),
                    Changes::ANGLES_XZ,
                ),
                (differ(yaw, old_yaw), Changes::ANGLES_Y),
                (self.model != before.model, Changes::MODEL),
                (self.frame != before.frame, Changes::FRAME),
                (self.skin != before.skin, Changes::SKIN),
                (self.colormap != before.colormap, Changes::COLORMAP),
                (self.effects != before.effects, Changes::EFFECTS),
                (
                    self.render_flags != before.render_flags,
                    Changes::RENDER_FLAGS,
                ),
                (self.solid != before.solid, Changes::SOLID),
                (self.scale != before.scale, Changes::SCALE),
                (self.opacity != before.opacity, Changes::ALPHA),
                (self.fatness != before.fatness, Changes::FATNESS),
                (
                    (self.draw_flags, self.own_light) != (before.draw_flags, before.own_light),
                    Changes::DRAW_FLAGS,
                ),
                (
                    self.bones != before.bones
                        || self.bones.is_empty()
                            && (self.base_bone, self.base_frame)
                                != (before.base_bone, before.base_frame),
                    Changes::BONES,
                ),
                (self.tint != before.tint, Changes::TINT),
                (glow(self) != glow(before), Changes::GLOW),
                (
                    (self.tag_entity, self.tag) != (before.tag_entity, before.tag),
                    Changes::TAG,
                ),
                (light(self) != light(before), Changes::LIGHT),
                (
                    (self.trail_effect, self.steady_effect)
                        != (before.trail_effect, before.steady_effect),
                    Changes::TRAIL,
                ),
                (
                    self.second_model != before.second_model,
                    Changes::SECOND_MODEL,
                ),
                (self.gravity != before.gravity, Changes::GRAVITY),
            ])
    }

    /// What `viewer` is told of an entity that it knows as `before`.
    fn changes_for(&self, before: &Self, viewer: Viewer) -> Changes {
        let mut changes = self.changes(before, viewer.own);
        if viewer.own == Some(self.entity) && self.velocity.iter().any(|part| *part != 0) {
            changes |= Changes::MOTION;
        }
        if viewer.followed == Some(self.entity) {
            let ([pitch, yaw, roll], [old_pitch, old_yaw, old_roll]) = (self.aim, before.aim);
            changes |= Changes::AIM
                | Changes::of(&[
                    ((pitch, roll) != (old_pitch, old_roll), Changes::ANGLES_XZ),
                    (yaw != old_yaw, Changes::ANGLES_Y),
                ]);
        }
        changes
    }

    /// All that is another than in an entity that nothing is known of.
    fn whole(&self) -> Changes {
        Changes::RESET | self.changes(&Self::default(), None)
    }

    /// `changes` with the sizes that this entity's numbers need.
    fn sized(&self, mut changes: Changes) -> Changes {
        let byte = u16::from(u8::MAX);
        let wide = [
            (Changes::MODEL, self.model > byte),
            (Changes::SECOND_MODEL, self.second_model > byte),
            (Changes::SKIN, self.skin > LOW_BYTE),
            (Changes::FRAME, self.frame > byte),
        ];
        if wide.iter().any(|(part, wide)| *wide && changes.has(*part)) {
            changes |= Changes::WIDE;
        }
        if changes.has(Changes::EFFECTS) {
            if self.effects > LOW_SHORT {
                changes |= Changes::WIDE_EFFECTS;
            } else if self.effects > LOW_BYTE {
                changes = changes.without(Changes::EFFECTS) | Changes::WIDE_EFFECTS;
            }
        }
        for (part, shift) in Changes::MORE.into_iter().rev() {
            if changes.byte(shift) != 0 {
                changes |= part;
            }
        }
        changes
    }
}

impl Message {
    /// `SV_EmitDeltaEntIndex`: the number of an entity, and whether it is `gone`.
    pub(super) fn write_delta_entity(&mut self, entity: EdictNumber, gone: Gone) {
        const LOW: i32 = (1 << ENTITY_LOW_BITS) - 1;
        let mark = match gone {
            Gone::No => 0,
            Gone::Yes => ENTITY_GONE,
        };
        let number = i32::try_from(entity.index()).unwrap_or(0);
        if number <= LOW {
            self.write_short(number | mark);
        } else {
            self.write_short(number & LOW | 1 << ENTITY_LOW_BITS | mark);
            self.write_byte(number >> ENTITY_LOW_BITS);
        }
    }

    /// `SVFTE_EmitBaseline`: all of an entity that has no number of its own.
    pub(super) fn write_whole_entity(&mut self, sent: &EntityState) {
        self.write_update(sent, sent.whole());
    }

    /// A number that is a short when others of its entity need one.
    fn write_wide(&mut self, changes: Changes, value: i32) {
        if changes.has(Changes::WIDE) {
            self.write_short(value);
        } else {
            self.write_byte(value);
        }
    }

    /// `SVFTE_WriteUpdate`.
    fn write_update(&mut self, sent: &EntityState, changes: Changes) {
        let mut changes = changes;
        if changes.has(Changes::AIM) {
            changes |= Changes::MOTION;
        }
        let changes = sent.sized(changes);
        self.write_byte(changes.byte(0).into());
        for (part, shift) in Changes::MORE {
            if changes.has(part) {
                self.write_byte(changes.byte(shift).into());
            }
        }
        if changes.has(Changes::FRAME) {
            self.write_wide(changes, sent.frame.into());
        }
        let [x, y, z] = sent.origin.get();
        if changes.has(Changes::ORIGIN_XY) {
            self.write_coord(x);
            self.write_coord(y);
        }
        if changes.has(Changes::ORIGIN_Z) {
            self.write_coord(z);
        }
        let [pitch, yaw, roll] = sent.angles;
        if changes.has(Changes::ANGLES_XZ) {
            self.write_angle(pitch);
            self.write_angle(roll);
        }
        if changes.has(Changes::ANGLES_Y) {
            self.write_angle(yaw);
        }
        let effects = sent.effects.cast_signed();
        if changes.has(Changes::WIDE_EFFECTS) {
            if changes.has(Changes::EFFECTS) {
                self.write_long(effects);
            } else {
                self.write_short(effects);
            }
        } else if changes.has(Changes::EFFECTS) {
            self.write_byte(effects);
        }
        if changes.has(Changes::MOTION) {
            self.write_motion(sent, changes);
        }
        if changes.has(Changes::MODEL) {
            self.write_wide(changes, sent.model.into());
        }
        if changes.has(Changes::SKIN) {
            self.write_wide(changes, sent.skin.cast_signed());
        }
        if changes.has(Changes::COLORMAP) {
            self.write_byte(sent.colormap.into());
        }
        if changes.has(Changes::SOLID) {
            self.write_solid(sent.solid);
        }
        self.write_looks(sent, changes);
    }

    /// How a player moves.
    fn write_motion(&mut self, sent: &EntityState, changes: Changes) {
        let mut parts = sent.motion();
        if changes.has(Changes::MOVETYPE) {
            parts |= motion::MOVETYPE;
        }
        if changes.has(Changes::AIM) {
            parts |= motion::AIM;
        }
        self.write_byte(parts.into());
        let sides = [motion::FORWARD, motion::SIDE, motion::UP];
        for (side, speed) in sides.into_iter().zip(sent.movement) {
            if parts & side != 0 {
                self.write_short(speed.into());
            }
        }
        if parts & motion::MOVETYPE != 0 {
            self.write_byte(sent.movetype.into());
        }
        let [x, y, z] = sent.velocity;
        if parts & motion::VELOCITY_XY != 0 {
            self.write_short(x.into());
            self.write_short(y.into());
        }
        if parts & motion::VELOCITY_Z != 0 {
            self.write_short(z.into());
        }
        if parts & motion::AGE != 0 {
            self.write_byte(sent.age.into());
        }
        if parts & motion::AIM != 0 {
            let [pitch, yaw, roll] = sent.aim;
            if changes.has(Changes::ANGLES_XZ) {
                self.write_short(pitch.into());
                self.write_short(roll.into());
            }
            if changes.has(Changes::ANGLES_Y) {
                self.write_short(yaw.into());
            }
        }
    }

    /// The size of a solid.
    fn write_solid(&mut self, solid: SolidSize) {
        if let Some(code) = solid.code() {
            self.write_byte(code.into());
        } else if let Some(short) = solid.short() {
            self.write_byte(SIZE_SHORT.into());
            self.write_short(short.into());
        } else {
            self.write_byte(SIZE_LONG.into());
            self.write_long(solid.bits().cast_signed());
        }
    }

    /// The parts that few entities have.
    fn write_looks(&mut self, sent: &EntityState, changes: Changes) {
        for (part, value) in [
            (Changes::RENDER_FLAGS, sent.render_flags),
            (Changes::ALPHA, sent.opacity),
            (Changes::SCALE, sent.scale),
        ] {
            if changes.has(part) {
                self.write_byte(value.into());
            }
        }
        if changes.has(Changes::BONES) {
            self.write_bones(sent);
        }
        if changes.has(Changes::DRAW_FLAGS) {
            self.write_byte(sent.draw_flags.into());
            if sent.draw_flags & LIGHT_KIND >= ADDS_LIGHT {
                self.write_byte(sent.own_light.into());
            }
        }
        if changes.has(Changes::TAG) {
            self.write_entity(usize::try_from(sent.tag_entity).unwrap_or(0));
            self.write_byte(sent.tag.into());
        }
        if changes.has(Changes::LIGHT) {
            for part in sent.light {
                self.write_short(part.into());
            }
            self.write_byte(sent.light_style.into());
            self.write_byte(sent.light_flags.into());
        }
        if changes.has(Changes::TRAIL) {
            let trail = sent.trail_effect & EFFECT_BITS;
            if sent.steady_effect == 0 {
                self.write_short(trail.into());
            } else {
                self.write_short((trail | TWO_EFFECTS).into());
                self.write_short((sent.steady_effect & EFFECT_BITS).into());
            }
        }
        if changes.has(Changes::TINT) {
            self.write_bytes(&sent.tint);
        }
        if changes.has(Changes::GLOW) {
            self.write_bytes(&[sent.glow_size, sent.glow_color]);
            self.write_bytes(&sent.glow);
        }
        if changes.has(Changes::FATNESS) {
            self.write_byte(sent.fatness.into());
        }
        if changes.has(Changes::SECOND_MODEL) {
            self.write_wide(changes, sent.second_model.into());
        }
        if changes.has(Changes::GRAVITY) {
            self.write_bytes(&sent.gravity);
        }
    }

    fn write_bones(&mut self, sent: &EntityState) {
        let mut parts = 0;
        if !sent.bones.is_empty() {
            parts |= HAS_BONES;
        }
        if (sent.base_bone, sent.base_frame) != (0, 0) {
            parts |= HAS_BASE;
        }
        self.write_byte(parts.into());
        if !sent.bones.is_empty() {
            let count = sent.bones.len().min(usize::from(u8::MAX));
            self.write_byte(i32::try_from(count).unwrap_or(0));
            for number in sent.bones.iter().take(count).flatten() {
                self.write_short((*number).into());
            }
        }
        if parts & HAS_BASE != 0 {
            self.write_byte(sent.base_bone.into());
            self.write_short(sent.base_frame.into());
        }
    }
}

/// `client->sentents`: the entities as a client was last told of them.
#[derive(Clone, Debug, Default)]
pub struct ToldEntities {
    /// `None` until a client is told of the first ones.
    told: Option<BTreeMap<EdictNumber, EntityState>>,
}

impl ToldEntities {
    /// The entities as the client was last told of them.
    #[cfg(test)]
    pub(super) fn known(&self) -> BTreeMap<EdictNumber, EntityState> {
        self.told.clone().unwrap_or_default()
    }

    /// `SVFTE_EmitPacketEntities`: tells `viewer` how the entities are at `time`. It keeps an
    /// entity that `now` does not have when `stays` says so.
    pub fn tell(
        &mut self,
        message: &mut Message,
        viewer: Viewer,
        time: f32,
        now: Vec<EntityState>,
        stays: impl Fn(EdictNumber) -> bool,
    ) {
        message.write_byte(SVC_UPDATE_ENTITIES.into());
        message.write_float(time);
        let told = self.told.get_or_insert_with(|| {
            message.write_delta_entity(EdictNumber::WORLD, Gone::Yes);
            BTreeMap::new()
        });
        let mut before = core::mem::take(told);
        for sent in now {
            let entity = sent.entity;
            let changes = match before.remove(&entity) {
                None => sent.whole(),
                Some(before) => sent.changes_for(&before, viewer),
            };
            if changes != Changes::default() {
                message.write_delta_entity(entity, Gone::No);
                message.write_update(&sent, changes);
            }
            told.insert(entity, sent);
        }
        for (entity, sent) in before {
            if stays(entity) {
                told.insert(entity, sent);
            } else {
                message.write_delta_entity(entity, Gone::Yes);
            }
        }
        message.write_short(0);
    }
}

#[cfg(test)]
mod tests;
