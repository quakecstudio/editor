// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/protocol.h, svcfte_soundextended, svcfte_soundlistshort, svcfte_lightstylecol, svcfte_modellistshort, svcfte_precache, svcfte_cgamepacket, svcfte_cgamepacket_sized, svcfte_temp_entity_sized, svcfte_spawnstaticsound2, FTESND_MOREFLAGS, FTESND_TIMEOFS, FTESND_PITCHADJ, FTESND_VELOCITY
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/sound.h, CF_SV_RELIABLE, CF_FORCELOOP, CF_NOSPACIALISE, CF_NOREVERB, CF_FOLLOW, CF_NOREPLACE, CF_SV_UNICAST, CF_SV_SENDVELOCITY, CF_NETWORKED

//! The messages that FTE's server adds to each game's own, from `engine/common/protocol.h`.

/// `svcfte_soundextended`: a sound that QuakeWorld's own message has no room for (FTEBI-26.4).
pub const SVC_SOUND_EXTENDED: u8 = 55;
/// `svcfte_soundlistshort`: a part of QuakeWorld's list of sounds after the 255th (FTEBI-30.10).
pub const SVC_SOUNDLIST_SHORT: u8 = 56;
/// `svcfte_modellistshort`: the same of the list of models.
pub const SVC_MODELLIST_SHORT: u8 = 60;
/// `svcfte_lightstylecol`: a light style with its colour (FTEBI-32.2).
pub const SVC_LIGHTSTYLECOL: i32 = 57;
/// `svcfte_precache`: a name added to a list after the level's start (FTEBI-30.3).
pub const SVC_PRECACHE: i32 = 77;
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
