// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/protocol.h, svcfte_soundlistshort, svcfte_lightstylecol, svcfte_modellistshort, svcfte_precache

//! The messages that FTE's server adds to each game's own, from `engine/common/protocol.h`.

/// `svcfte_soundlistshort`: a part of QuakeWorld's list of sounds after the 255th (FTEBI-30.10).
pub const SVC_SOUNDLIST_SHORT: u8 = 56;
/// `svcfte_modellistshort`: the same of the list of models.
pub const SVC_MODELLIST_SHORT: u8 = 60;
/// `svcfte_lightstylecol`: a light style with its colour (FTEBI-32.2).
pub const SVC_LIGHTSTYLECOL: i32 = 57;
/// `svcfte_precache`: a name added to a list after the level's start (FTEBI-30.3).
pub const SVC_PRECACHE: i32 = 77;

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
