// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_ents.c, SV_EmitDeltaEntIndex, SVFTE_DeltaPredCalcBits, SVFTE_DeltaCalcBits, SVFTE_WriteUpdate, SVFTE_EmitBaseline, SVFTE_EmitPacketEntities
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_ents.c, CLFTE_ReadDelta, CLFTE_ParseBaseline, CLFTE_ParseEntities
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, MSG_ReadSize16, MSG_WriteSize16

//! How FTEQW's server tells a client of the entities, and how the client reads it: what of each has
//! changed since the last message (FTENET-1).

use core::fmt;
use core::ops::{BitOr, BitOrAssign};
use std::collections::BTreeMap;
use std::error::Error;
use std::rc::Rc;

use qc_edict::EdictNumber;
use qc_vm::convert::double_to_int;
use qs_units::Vec3;

use super::sent::{SentBone, SentEntity, SolidSize};
use crate::messages::Message;
use crate::reading::Reader;

/// `svcfte_updateentities`.
pub(super) const SVC_UPDATE_ENTITIES: u8 = 86;

/// The number of an entity that is gone.
const GONE: i32 = 0x8000;
/// A number from here up takes a third byte.
const LARGE: usize = 0x4000;
const LARGE_BITS: u32 = 14;
const LOW_NUMBER: i32 = 0x3fff;
const BYTE: u32 = 8;
const LOW_BYTE: u32 = 0xff;
const LOW_SHORT: u32 = 0xffff;
/// `MLS_MASK` and `MLS_ADDLIGHT`: the light of Hexen II's flags, of which the last two have
/// `abslight` with them.
const LIGHT_KIND: u8 = 7;
const ADDS_LIGHT: u8 = 6;
/// The bits of an effect's number, and the one that says that another follows.
const EFFECT_BITS: u16 = 0x3fff;
const TWO_EFFECTS: u16 = 0x8000;
/// What a bone's data has: the bones, and the animation of the lower ones.
const HAS_BONES: u8 = 0x80;
const HAS_BASE: u8 = 0x40;
/// `ES_SOLID_HULL1` and `ES_SOLID_HULL2`: the two boxes that id's maps have hulls for.
const PLAYER_BOX: SolidSize = SolidSize::new(0x8020_1810);
const LARGE_BOX: SolidSize = SolidSize::new(0x8040_1820);
/// The parts of a size: how far down it goes and where its top is, from 32768 below.
const TOP_AT: u32 = 16;
const LOWEST: u32 = 32768;
/// A size of 16 bits counts in eighths, and its top from 32 below.
const EIGHTH: u32 = 8;
const BELOW: u32 = 32;
const SHORT_SIDE: u32 = 0x1f;
const SHORT_TOP: u32 = 0x3f;
const SHORT_DOWN_AT: u32 = 5;
const SHORT_TOP_AT: u32 = 10;
/// How the size of a solid is sent.
const SIZE_NOT: u8 = 0;
const SIZE_MODEL: u8 = 1;
const SIZE_PLAYER: u8 = 2;
const SIZE_LARGE: u8 = 3;
const SIZE_SHORT: u8 = 16;
const SIZE_LONG: u8 = 32;
/// The steps of a short angle in a degree.
const ANGLE_STEPS: f64 = 65536.0 / 360.0;
/// A player's model leans a third of the way that the player looks, and the other way.
const LEAN: f32 = -3.0;

/// `UF_*`: which parts of an entity a message has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Changes(u64);

impl Changes {
    const FRAME: Self = Self(1);
    const ORIGIN_XY: Self = Self(1 << 1);
    const ORIGIN_Z: Self = Self(1 << 2);
    const ANGLES_XZ: Self = Self(1 << 3);
    const ANGLES_Y: Self = Self(1 << 4);
    const EFFECTS: Self = Self(1 << 5);
    const MOTION: Self = Self(1 << 6);
    const EXTENDED: Self = Self(1 << 7);
    const RESET: Self = Self(1 << 8);
    /// The frame, the skin and the models are shorts.
    const WIDE: Self = Self(1 << 9);
    const MODEL: Self = Self(1 << 10);
    const SKIN: Self = Self(1 << 11);
    const COLORMAP: Self = Self(1 << 12);
    const SOLID: Self = Self(1 << 13);
    const RENDER_FLAGS: Self = Self(1 << 14);
    const EXTENDED_2: Self = Self(1 << 15);
    const ALPHA: Self = Self(1 << 16);
    const SCALE: Self = Self(1 << 17);
    const BONES: Self = Self(1 << 18);
    const DRAW_FLAGS: Self = Self(1 << 19);
    const TAG: Self = Self(1 << 20);
    const LIGHT: Self = Self(1 << 21);
    const TRAIL: Self = Self(1 << 22);
    const EXTENDED_3: Self = Self(1 << 23);
    const TINT: Self = Self(1 << 24);
    const GLOW: Self = Self(1 << 25);
    const FATNESS: Self = Self(1 << 26);
    const SECOND_MODEL: Self = Self(1 << 27);
    const GRAVITY: Self = Self(1 << 28);
    /// The effects are a short, or a long when `EFFECTS` is there too.
    const WIDE_EFFECTS: Self = Self(1 << 29);
    const UNUSED: Self = Self(1 << 30 | 1 << 31);
    /// Only the server's: the way that the player moves is another.
    const MOVETYPE: Self = Self(1 << 32);
    /// Only the server's: where the player looks is sent as it is.
    const AIM: Self = Self(1 << 33);

    /// Whether one of `parts` is there.
    const fn has(self, parts: Self) -> bool {
        self.0 & parts.0 != 0
    }

    const fn without(self, parts: Self) -> Self {
        Self(self.0 & !parts.0)
    }

    /// The parts of `list` whose value is another than it was.
    fn of(list: &[(bool, Self)]) -> Self {
        let changed = list.iter().filter(|(is_changed, _)| *is_changed);
        changed.fold(Self::default(), |all, (_, part)| all | *part)
    }

    /// The byte that starts at bit `shift`.
    fn byte(self, shift: u32) -> u8 {
        let [byte, ..] = (self.0 >> shift).to_le_bytes();
        byte
    }
}

impl BitOr for Changes {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitOrAssign for Changes {
    fn bitor_assign(&mut self, other: Self) {
        *self = *self | other;
    }
}

/// `UFP_*`: which parts of a player's movement a message has.
mod motion {
    pub(super) const FORWARD: u8 = 1;
    pub(super) const SIDE: u8 = 1 << 1;
    pub(super) const UP: u8 = 1 << 2;
    pub(super) const MOVETYPE: u8 = 1 << 3;
    pub(super) const VELOCITY_XY: u8 = 1 << 4;
    pub(super) const VELOCITY_Z: u8 = 1 << 5;
    pub(super) const AGE: u8 = 1 << 6;
    pub(super) const AIM: u8 = 1 << 7;
}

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

/// Whose entities a server's message is about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Viewer {
    /// The client's own player.
    pub(crate) own: Option<EdictNumber>,
    /// The player whom the client follows.
    pub(crate) followed: Option<EdictNumber>,
}

impl SentEntity {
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
        for (from, part) in [
            (Changes::TINT.0.trailing_zeros(), Changes::EXTENDED_3),
            (Changes::ALPHA.0.trailing_zeros(), Changes::EXTENDED_2),
            (Changes::RESET.0.trailing_zeros(), Changes::EXTENDED),
        ] {
            if changes.byte(from) != 0 {
                changes |= part;
            }
        }
        changes
    }
}

impl Message {
    /// `SV_EmitDeltaEntIndex`: the number of an entity, and whether it is `gone`.
    pub(super) fn write_delta_entity(&mut self, entity: EdictNumber, gone: Gone) {
        let mark = match gone {
            Gone::No => 0,
            Gone::Yes => GONE,
        };
        let number = i32::try_from(entity.index()).unwrap_or(0);
        if entity.index() < LARGE {
            self.write_short(number | mark);
        } else {
            self.write_short(number & LOW_NUMBER | 1 << LARGE_BITS | mark);
            self.write_byte(number >> LARGE_BITS);
        }
    }

    /// `SVFTE_EmitBaseline`: all of an entity that has no number of its own.
    pub(super) fn write_whole_entity(&mut self, sent: &SentEntity) {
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
    fn write_update(&mut self, sent: &SentEntity, changes: Changes) {
        let mut changes = changes;
        if changes.has(Changes::AIM) {
            changes |= Changes::MOTION;
        }
        let changes = sent.sized(changes);
        self.write_byte(changes.byte(0).into());
        for (more, part) in [
            (Changes::EXTENDED, Changes::RESET),
            (Changes::EXTENDED_2, Changes::ALPHA),
            (Changes::EXTENDED_3, Changes::TINT),
        ] {
            if changes.has(more) {
                self.write_byte(changes.byte(part.0.trailing_zeros()).into());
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
    fn write_motion(&mut self, sent: &SentEntity, changes: Changes) {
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
        let known = [
            (SolidSize::NOT, SIZE_NOT),
            (SolidSize::MODEL, SIZE_MODEL),
            (PLAYER_BOX, SIZE_PLAYER),
            (LARGE_BOX, SIZE_LARGE),
        ];
        if let Some((_, size)) = known.into_iter().find(|(known, _)| *known == solid) {
            self.write_byte(size.into());
        } else if let Some(short) = solid.short() {
            self.write_byte(SIZE_SHORT.into());
            self.write_short(short.into());
        } else {
            self.write_byte(SIZE_LONG.into());
            self.write_long(solid.bits().cast_signed());
        }
    }

    /// The parts that few entities have.
    fn write_looks(&mut self, sent: &SentEntity, changes: Changes) {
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

    fn write_bones(&mut self, sent: &SentEntity) {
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

/// Whether an entity is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gone {
    No,
    Yes,
}

impl SolidSize {
    /// The size as `MSG_WriteSize16` packs it, when nothing of it is lost.
    fn short(self) -> Option<u16> {
        let [side, down, ..] = self.bits().to_le_bytes();
        let side = u32::from(side).wrapping_div(EIGHTH);
        let down = u32::from(down).wrapping_div(EIGHTH);
        let top = (self.bits() >> TOP_AT).wrapping_sub(LOWEST.wrapping_sub(BELOW));
        let top = top.wrapping_div(EIGHTH) & SHORT_TOP;
        let short = u16::try_from(side | down << SHORT_DOWN_AT | top << SHORT_TOP_AT).ok()?;
        (Self::of_short(short) == self).then_some(short)
    }

    /// `MSG_ReadSize16`.
    fn of_short(short: u16) -> Self {
        let short = u32::from(short);
        if short == Self::MODEL.bits() {
            return Self::MODEL;
        }
        let part = |at: u32, bits: u32| (short >> at & bits).wrapping_mul(EIGHTH);
        let top = part(SHORT_TOP_AT, SHORT_TOP).wrapping_add(LOWEST.wrapping_sub(BELOW));
        Self::new(part(0, SHORT_SIDE) | part(SHORT_DOWN_AT, SHORT_SIDE) << BYTE | top << TOP_AT)
    }
}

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

    fn read(&mut self, sent: &mut SentEntity) -> Result<(), UpdateError> {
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

    fn read_motion(&mut self, sent: &mut SentEntity) {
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
        Ok(match self.message.byte_u8() {
            SIZE_NOT => SolidSize::NOT,
            SIZE_MODEL => SolidSize::MODEL,
            SIZE_PLAYER => PLAYER_BOX,
            SIZE_LARGE => LARGE_BOX,
            SIZE_SHORT => SolidSize::of_short(low_short(self.message.short())),
            SIZE_LONG => SolidSize::new(self.message.long().cast_unsigned()),
            size => return Err(UpdateError::SolidSize(size)),
        })
    }

    fn read_looks(&mut self, sent: &mut SentEntity) -> Result<(), UpdateError> {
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
            sent.tag_entity = message.entity();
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

    fn read_bones(&mut self, sent: &mut SentEntity) -> Result<(), UpdateError> {
        let message = &mut *self.message;
        let parts = message.byte_u8();
        sent.bones = if parts & HAS_BONES == 0 {
            Rc::default()
        } else {
            let count = message.byte_u8();
            let bone = |_| SentBone::default().map(|_| signed_short(message.short()));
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

/// The low 16 bits of a number, as C keeps them in an `unsigned short`.
pub(super) const fn low_short(value: i32) -> u16 {
    let [low, high, ..] = value.to_le_bytes();
    u16::from_le_bytes([low, high])
}

/// The low 16 bits of a number, as C keeps them in a `short`.
pub(super) const fn signed_short(value: i32) -> i16 {
    low_short(value).cast_signed()
}

impl Reader<'_> {
    /// The number of an entity, and whether it is gone. `None` at the end of the list.
    pub(super) fn delta_entity(&mut self) -> Option<(EdictNumber, Gone)> {
        let first = i32::from(low_short(self.short()));
        let mut number = first & LOW_NUMBER;
        if first & 1 << LARGE_BITS != 0 {
            number |= self.byte() << LARGE_BITS;
        }
        let gone = if first & GONE == 0 {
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
    fn updated_entity(&mut self, before: Option<&SentEntity>) -> Result<SentEntity, UpdateError> {
        let mut bits = self.byte_u8().into();
        for (more, part) in [
            (Changes::EXTENDED, Changes::RESET),
            (Changes::EXTENDED_2, Changes::ALPHA),
            (Changes::EXTENDED_3, Changes::TINT),
        ] {
            if Changes(bits).has(more) {
                bits |= u64::from(self.byte_u8()) << part.0.trailing_zeros();
            }
        }
        let changes = Changes(bits);
        if changes.has(Changes::UNUSED) {
            let unknown = u32::try_from(bits & Changes::UNUSED.0).unwrap_or(0);
            return Err(UpdateError::UnknownParts(unknown));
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
    pub fn whole_entity(&mut self) -> Result<SentEntity, UpdateError> {
        self.updated_entity(None)
    }
}

/// `client->sentents`: the entities as a client was last told of them.
#[derive(Clone, Debug, Default)]
pub(crate) struct ToldEntities {
    /// `None` until a client is told of the first ones.
    told: Option<BTreeMap<EdictNumber, SentEntity>>,
}

impl ToldEntities {
    /// `SVFTE_EmitPacketEntities`: tells `viewer` how the entities are at `time`. It keeps an
    /// entity that `now` does not have when `stays` says so.
    pub(crate) fn tell(
        &mut self,
        message: &mut Message,
        viewer: Viewer,
        time: f32,
        now: Vec<SentEntity>,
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

/// The entities as the server's last message has them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SentEntities {
    /// `cl.gametime`: when they were so, by the server's clock.
    pub time: f32,
    pub entities: BTreeMap<EdictNumber, SentEntity>,
    /// `sequence`: which message last said something of each entity.
    updates: BTreeMap<EdictNumber, u32>,
    /// How many messages there have been.
    count: u32,
}

impl SentEntities {
    /// `CLFTE_ParseEntities`: reads what comes after `svcfte_updateentities`.
    pub fn read(&mut self, message: &mut Reader<'_>) -> Result<(), UpdateError> {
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

    /// The next message, which says something of each of `entities` and of no other.
    #[cfg(test)]
    pub(super) fn then(&self, time: f32, entities: &[SentEntity]) -> Self {
        let mut next = Self {
            time,
            count: self.count.wrapping_add(1),
            ..self.clone()
        };
        for sent in entities {
            next.entities.insert(sent.entity, sent.clone());
            next.updates.insert(sent.entity, next.count);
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
