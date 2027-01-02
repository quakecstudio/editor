// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/protocol.h, svc_setportalstate, svcfte_spawnstatic2, svcfte_spawnbaseline2, svcfte_csqcentities, svcfte_csqcentities_sized, svcfte_updatestatstring, svcfte_updatestatfloat, svcfte_updateentities, svcfte_soundextended, svcfte_soundlistshort, svcfte_lightstylecol, svcfte_modellistshort, svcfte_precache, svcfte_cgamepacket, svcfte_cgamepacket_sized, svcfte_temp_entity_sized, svcfte_spawnstaticsound2, svcfte_particle2, svcfte_particle3, svcfte_particle4, svcfte_customtempent, svcfte_showpic, svcfte_hidepic, svcfte_movepic, svcfte_updatepic, svcfte_effect, svcfte_effect2, svcfte_trailparticles, svcfte_pointparticles, svcfte_pointparticles1, CTE_CUSTOMCOUNT, CTE_ISBEAM, FTESND_MOREFLAGS, FTESND_TIMEOFS, FTESND_PITCHADJ, FTESND_VELOCITY
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/sound.h, CF_SV_RELIABLE, CF_FORCELOOP, CF_NOSPACIALISE, CF_NOREVERB, CF_FOLLOW, CF_NOREPLACE, CF_SV_UNICAST, CF_SV_SENDVELOCITY, CF_NETWORKED

//! The messages that FTE's server adds to each game's own, from `engine/common/protocol.h`.

pub mod changes;
mod entity_state;
mod temp_entities;

pub use entity_state::{BoneState, ClothesUse, EntityState, GROWS_FROM_ORIGIN, SolidSize};
pub use temp_entities::TempEntity;

/// `svcfte_soundextended`: a sound that QuakeWorld's own message has no room for (FTEBI-26.4).
pub const SVC_SOUND_EXTENDED: u8 = 55;
/// `svcfte_soundlistshort`: a part of QuakeWorld's list of sounds after the 255th (FTEBI-30.10).
pub const SVC_SOUNDLIST_SHORT: u8 = 56;
/// `svcfte_modellistshort`: the same of the list of models.
pub const SVC_MODELLIST_SHORT: u8 = 60;
/// `svcfte_lightstylecol`: a light style with its colour (FTEBI-32.2).
pub const SVC_LIGHTSTYLECOL: i32 = 57;
/// `svcfte_particle2`: Hexen II's particles, whose speeds are in a box (FTEBI-27.9).
pub const SVC_PARTICLE2: i32 = 63;
/// `svcfte_particle3`: the same, which start in a box.
pub const SVC_PARTICLE3: i32 = 64;
/// `svcfte_particle4`: the same, which start in a ball.
pub const SVC_PARTICLE4: i32 = 65;
/// `svcfte_customtempent`: an effect that the program has made (FTEBI-28).
pub const SVC_CUSTOM_EFFECT: i32 = 67;
/// `svcfte_showpic`: a picture on the screen (FTEBI-29.1).
pub const SVC_SHOWPIC: i32 = 69;
/// `svcfte_hidepic`.
pub const SVC_HIDEPIC: i32 = 70;
/// `svcfte_movepic`.
pub const SVC_MOVEPIC: i32 = 71;
/// `svcfte_updatepic`.
pub const SVC_UPDATEPIC: i32 = 72;
/// `svcfte_effect`: a sprite's frames at a place (FTEBI-27.8).
pub const SVC_EFFECT: i32 = 74;
/// `svc_setportalstate`: whether a portal of the map is open (FTEBI-39.7).
pub const SVC_SETPORTALSTATE: i32 = 62;
/// `PS_NEW`, `PS_AREANUMS` and `PS_PORTALNUM`: the message has the numbers of the portal and of two
/// areas.
pub const PORTAL_STATE: i32 = 0xe0;
/// `PS_LARGE`: the numbers of [`SVC_SETPORTALSTATE`] are shorts.
pub const PORTAL_SHORTS: i32 = 2;
/// `svcfte_effect2`: the same with two bytes for the model and for the first frame.
pub const SVC_EFFECT2: i32 = 75;
/// `svcfte_trailparticles`: an effect along a line, by its number (FTEBI-27.10).
pub const SVC_TRAILPARTICLES: i32 = 80;
/// `svcfte_pointparticles`: an effect at a place.
pub const SVC_POINTPARTICLES: i32 = 81;
/// `svcfte_pointparticles1`: the same, one and without a velocity.
pub const SVC_POINTPARTICLES1: i32 = 82;
/// `svcfte_precache`: a name added to a list after the level's start (FTEBI-30.3).
pub const SVC_PRECACHE: i32 = 77;
/// `svcfte_spawnstatic2`: an entity that stays as it is (FTENET-3.8).
pub const SVC_SPAWN_STATIC: u8 = 21;
/// `svcfte_spawnbaseline2`, which stands for the same in Hexen II, whose number 21 is rain. Ours
/// sends no baselines.
pub const SVC_SPAWN_STATIC_HEXEN2: u8 = 66;
/// `svcfte_csqcentities`: the entities that the client's program is told of (FTENET-4.3).
pub const SVC_PROGRAM_ENTITIES: u8 = 76;
/// `svcfte_updatestatstring`: a text about the player (FTENET-5.1).
pub const SVC_STAT_TEXT: u8 = 78;
/// `svcfte_updatestatfloat`: a number about the player that has a fraction.
pub const SVC_STAT_FLOAT: u8 = 79;
/// `svcfte_updateentities`: what has changed of the entities (FTENET-1.1).
pub const SVC_UPDATE_ENTITIES: u8 = 86;
/// `svcfte_csqcentities_sized`: [`SVC_PROGRAM_ENTITIES`] with the length of each entity's part.
pub const SVC_PROGRAM_ENTITIES_SIZED: u8 = 92;
/// `svcfte_cgamepacket`: a message for the client program, and the same with its length.
pub const SVC_CGAMEPACKET: u8 = 83;
/// `svcfte_cgamepacket_sized`.
pub const SVC_CGAMEPACKET_SIZED: u8 = 90;
/// `svcfte_temp_entity_sized`: `svc_temp_entity` with its length (FTEBI-24.6).
pub const SVC_TEMP_ENTITY_SIZED: u8 = 91;
/// `svcfte_spawnstaticsound2`: a sound of the map past number 255 (FTEBI-26.8).
pub const SVC_STATIC_SOUND_EXTENDED: u8 = 94;

/// `FTESND_MOREFLAGS`: a sound's message has more bits than the first byte (FTEBI-26.4).
pub const SND_MOREFLAGS: i32 = 1 << 2;
/// `FTESND_TIMEOFS`: it says where in the sample to start.
pub const SND_TIMEOFS: i32 = 1 << 6;
/// `FTESND_PITCHADJ`: it has a pitch.
pub const SND_PITCHADJ: i32 = 1 << 7;
/// `FTESND_VELOCITY`: it has a velocity.
pub const SND_VELOCITY: i32 = 1 << 8;
/// How far the sound's own flags are above these.
pub const SND_FLAGS_SHIFT: u32 = 8;

/// `CF_SV_RELIABLE`: the sound's message may not be lost (FTEBI-26.3).
pub const SOUND_RELIABLE: i32 = 1;
/// `CF_FORCELOOP`: the sound starts again when it ends.
pub const SOUND_LOOPS: i32 = 2;
/// `CF_NOSPACIALISE`: it is as loud on both sides.
pub const SOUND_CENTRED: i32 = 4;
/// `CF_NOREVERB`: the room does not change it.
pub const SOUND_DRY: i32 = 32;
/// `CF_FOLLOW`: it moves with its entity.
pub const SOUND_FOLLOWS: i32 = 64;
/// `CF_NOREPLACE`: it does not start while the channel plays.
pub const SOUND_WAITS: i32 = 128;
/// `CF_SV_UNICAST`: it is for `msg_entity` alone.
pub const SOUND_FOR_ONE: i32 = 256;
/// `CF_SV_SENDVELOCITY`: its message has the entity's velocity.
pub const SOUND_SENDS_VELOCITY: i32 = 512;
/// `CF_NETWORKED`: the flags that a client is told.
pub const SOUND_TOLD: i32 = SOUND_CENTRED | SOUND_DRY | SOUND_LOOPS | SOUND_FOLLOWS | SOUND_WAITS;

/// The colours that a style of [`SVC_LIGHTSTYLECOL`] has: one bit each for red, green and blue.
pub const STYLE_COLORS: [i32; 3] = [1, 1 << 1, 1 << 2];
/// The style's number has a second byte.
pub const STYLE_WIDE: i32 = 0x40;
/// Each colour that the style has is a short.
pub const STYLE_TINTED: i32 = 0x80;
/// What a colour of 1 is in such a short.
pub const STYLE_TINT_SCALE: f32 = 1024.0;

/// `PC_SOUND`: the number in [`SVC_PRECACHE`] is a sound's.
pub const PRECACHE_SOUND: usize = 0x8000;
/// `PC_PARTICLE`: the number is a particle effect's.
pub const PRECACHE_EFFECT: usize = 0x4000;

/// The bit of the length in [`SVC_TEMP_ENTITY_SIZED`] that says that the numbers are Quake's.
pub const QUAKE_FORM: i32 = 0x8000;

/// The number in [`SVC_CUSTOM_EFFECT`] that says how another effect looks.
pub const EFFECT_LOOKS: i32 = 255;
/// The bit of the entity in [`SVC_CUSTOM_EFFECT`] that takes the effect away.
pub const EFFECT_GONE: i32 = 0x8000;

/// `CTE_*`: what an effect that a program has made has beside its place (FTEBI-28.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffectStyle(i32);

impl EffectStyle {
    pub const COUNT: Self = Self(1);
    pub const DIRECTION: Self = Self(1 << 1);
    pub const STAINS: Self = Self(1 << 2);
    pub const GLOWS: Self = Self(1 << 3);
    pub const FADES: Self = Self(1 << 4);
    pub const VELOCITY: Self = Self(1 << 5);
    pub const PERSISTS: Self = Self(1 << 6);
    pub const BEAM: Self = Self(1 << 7);

    #[must_use]
    pub const fn from_bits(bits: i32) -> Self {
        Self(bits)
    }

    pub(crate) const fn bits(self) -> i32 {
        self.0
    }

    #[must_use]
    pub const fn has(self, part: Self) -> bool {
        self.0 & part.0 != 0
    }
}

/// The low 16 bits of a number, as C keeps them in an `unsigned short`.
#[must_use]
pub const fn low_short(value: i32) -> u16 {
    let [low, high, ..] = value.to_le_bytes();
    u16::from_le_bytes([low, high])
}

/// The low 16 bits of a number, as C keeps them in a `short`.
#[must_use]
pub const fn signed_short(value: i32) -> i16 {
    low_short(value).cast_signed()
}
