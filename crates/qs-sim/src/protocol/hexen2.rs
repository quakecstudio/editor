// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/protocol.h, PROTOCOL_RAVEN_111, PROTOCOL_RAVEN_112, PROTOCOL_UQE_113, svc_stopsound, svc_raineffect, svc_particle2, svc_cutscene, svc_midi_name, svc_updateclass, svc_particle3, svc_particle4, svc_set_view_flags, svc_clear_view_flags, svc_start_effect, svc_end_effect, svc_plaque, svc_particle_explosion, svc_set_view_tint, svc_reference, svc_clear_edicts, svc_update_inv, svc_setangle_interpolate, svc_update_kingofhill, svc_toggle_statbar, svc_sound_update_pos, svc_mod_name, svc_skybox, clc_inv_select, clc_frame, U_CLEAR_ENT, U_ENT_OFF, U_MOREBITS2, U_SKIN, U_EFFECTS, U_SCALE, U_COLORMAP, SU_IDEALROLL, SU_SC1, SU_SC2, SC1_HEALTH, SC2_RINGS_LOW, SC2_OBJ, SC2_OBJ2, SC1_STAT_BAR, SC2_STAT_BAR, SC1_INV, SC2_INV, SND_OVERFLOW, SND_OVERFLOW2, MAX_CLIENT_STATES, MAX_FRAMES

//! Hexen II's protocol 19 where it is not Quake's (`docs/spec/hexen2.md`, H2-13 and H2-18): the
//! numbers of the messages its server and client send and the bits of their updates, as
//! `engine/hexen2/protocol.h` defines them for both.

/// `PROTOCOL_RAVEN_111`, "official 1.11 update".
pub const PROTOCOL_RAVEN_111: i32 = 18;
/// `PROTOCOL_RAVEN_112`, "1.12, mission pack": `PROTOCOL_VERSION`, what the server sends.
pub const PROTOCOL_RAVEN_112: i32 = 19;
/// `PROTOCOL_UQE_113`, "Korax UQE patch 1.13".
pub const PROTOCOL_UQE_113: i32 = 20;

/// The server's messages where they are not Quake's, `svc_*`.
pub const SVC_STOPSOUND: i32 = 16;
pub const SVC_RAINEFFECT: i32 = 21;
pub const SVC_PARTICLE2: i32 = 34;
pub const SVC_CUTSCENE: i32 = 35;
pub const SVC_MIDI_NAME: i32 = 36;
pub const SVC_UPDATECLASS: i32 = 37;
pub const SVC_PARTICLE3: i32 = 38;
pub const SVC_PARTICLE4: i32 = 39;
pub const SVC_SET_VIEW_FLAGS: i32 = 40;
pub const SVC_CLEAR_VIEW_FLAGS: i32 = 41;
pub const SVC_START_EFFECT: i32 = 42;
pub const SVC_END_EFFECT: i32 = 43;
pub const SVC_PLAQUE: i32 = 44;
pub const SVC_PARTICLE_EXPLOSION: i32 = 45;
pub const SVC_SET_VIEW_TINT: i32 = 46;
pub const SVC_REFERENCE: i32 = 47;
pub const SVC_CLEAR_EDICTS: i32 = 48;
pub const SVC_UPDATE_INV: i32 = 49;
pub const SVC_SETANGLE_INTERPOLATE: i32 = 50;
pub const SVC_UPDATE_KINGOFHILL: i32 = 51;
pub const SVC_TOGGLE_STATBAR: i32 = 52;
pub const SVC_SOUND_UPDATE_POS: i32 = 53;
pub const SVC_MOD_NAME: i32 = 54;
pub const SVC_SKYBOX: i32 = 55;

/// The client's messages where they are not Quake's: `clc_inv_select` and `clc_frame`.
pub const CLC_INV_SELECT: i32 = 5;
pub const CLC_FRAME: i32 = 6;

/// The update bits where they are not Quake's.
pub const U_CLEAR_ENT: i32 = 1 << 11;
pub const U_ENT_OFF: i32 = 1 << 13;
pub const U_MOREBITS2: i32 = 1 << 15;
pub const U_SKIN: i32 = 1 << 16;
pub const U_EFFECTS: i32 = 1 << 17;
pub const U_SCALE: i32 = 1 << 18;
pub const U_COLORMAP: i32 = 1 << 19;

/// The client data bits where they are not Quake's: `SU_IDEALROLL`, "I'll take that available
/// bit", and `SU_SC1` and `SU_SC2`, which the client data no longer carries.
pub const SU_IDEALROLL: i32 = 1 << 8;
pub const SU_SC1: i32 = 1 << 9;
pub const SU_SC2: i32 = 1 << 15;

/// `SC2_OBJ` and `SC2_OBJ2`: the objectives' masks, after [`SC2_FIELDS`].
pub const SC2_OBJECTIVES: [u32; 2] = [1 << 22, 1 << 23];
/// `SC1_STAT_BAR` and `SC2_STAT_BAR`: "those items that need to generate a stat bar change".
pub const SC1_STAT_BAR: u32 = 0x01ff_ffff;
pub const SC2_STAT_BAR: u32 = 0x0000_001e;
/// `SC1_INV` and `SC2_INV`: "those items in the inventory".
pub const SC1_INV: u32 = 0x01ff_fc00;
pub const SC2_INV: u32 = 0;

/// `SND_OVERFLOW`, "add 256 to snd num", and `SND_OVERFLOW2`, "add 512 to snd num: a UQE/1.13
/// thing".
pub const SND_OVERFLOW: i32 = 1 << 2;
pub const SND_OVERFLOW2: i32 = 1 << 3;

/// `MAX_CLIENT_STATES`: the entries one frame of a client keeps.
pub const MAX_CLIENT_STATES: usize = 150;
/// `MAX_FRAMES`: the frames a client may acknowledge.
pub const MAX_FRAMES: u8 = 5;

/// How `svc_update_inv` carries a field of the player's edict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvWire {
    /// `MSG_WriteByte`.
    Byte,
    /// `MSG_WriteShort`.
    Short,
    /// `MSG_WriteLong`.
    Long,
    /// `MSG_WriteFloat`.
    Float,
    /// `MSG_WriteString`.
    Text,
    /// `MSG_WriteByte` of an entity's number.
    EntityByte,
}

/// `SC1_*`, the fields of `svc_update_inv`'s first mask, bit by bit from bit 0.
pub const SC1_FIELDS: [(&str, InvWire); 32] = [
    ("health", InvWire::Short),
    ("level", InvWire::Byte),
    ("intelligence", InvWire::Byte),
    ("wisdom", InvWire::Byte),
    ("strength", InvWire::Byte),
    ("dexterity", InvWire::Byte),
    ("weapon", InvWire::Byte),
    ("bluemana", InvWire::Byte),
    ("greenmana", InvWire::Byte),
    ("experience", InvWire::Long),
    ("cnt_torch", InvWire::Byte),
    ("cnt_h_boost", InvWire::Byte),
    ("cnt_sh_boost", InvWire::Byte),
    ("cnt_mana_boost", InvWire::Byte),
    ("cnt_teleport", InvWire::Byte),
    ("cnt_tome", InvWire::Byte),
    ("cnt_summon", InvWire::Byte),
    ("cnt_invisibility", InvWire::Byte),
    ("cnt_glyph", InvWire::Byte),
    ("cnt_haste", InvWire::Byte),
    ("cnt_blast", InvWire::Byte),
    ("cnt_polymorph", InvWire::Byte),
    ("cnt_flight", InvWire::Byte),
    ("cnt_cubeofforce", InvWire::Byte),
    ("cnt_invincibility", InvWire::Byte),
    ("artifact_active", InvWire::Float),
    ("artifact_low", InvWire::Float),
    ("movetype", InvWire::Byte),
    ("cameramode", InvWire::EntityByte),
    ("hasted", InvWire::Float),
    ("inventory", InvWire::Byte),
    ("rings_active", InvWire::Float),
];

/// `SC2_*` up to `SC2_FLAGS`, bit by bit from bit 0; [`SC2_OBJECTIVES`] follow.
pub const SC2_FIELDS: [(&str, InvWire); 22] = [
    ("rings_low", InvWire::Float),
    ("armor_amulet", InvWire::Byte),
    ("armor_bracer", InvWire::Byte),
    ("armor_breastplate", InvWire::Byte),
    ("armor_helmet", InvWire::Byte),
    ("ring_flight", InvWire::Byte),
    ("ring_water", InvWire::Byte),
    ("ring_turning", InvWire::Byte),
    ("ring_regeneration", InvWire::Byte),
    ("haste_time", InvWire::Float),
    ("tome_time", InvWire::Float),
    ("puzzle_inv1", InvWire::Text),
    ("puzzle_inv2", InvWire::Text),
    ("puzzle_inv3", InvWire::Text),
    ("puzzle_inv4", InvWire::Text),
    ("puzzle_inv5", InvWire::Text),
    ("puzzle_inv6", InvWire::Text),
    ("puzzle_inv7", InvWire::Text),
    ("puzzle_inv8", InvWire::Text),
    ("max_health", InvWire::Short),
    ("max_mana", InvWire::Byte),
    ("flags", InvWire::Float),
];
