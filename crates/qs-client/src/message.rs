// SPDX-License-Identifier: GPL-3.0-or-later

//! The numbers of a server message: its commands, and the bits that say what each has.

pub use qs_sim::reading::Reader;
pub(crate) use qs_sim::reading::StringEnd;

/// `protocol.h`'s "`#define U_SIGNAL (1<<7)`": a message byte with it set is an entity update,
/// its other bits the update's first bits (`CL_ParseUpdate (cmd&127)`, `cl_parse.c`).
pub(crate) const U_SIGNAL: i32 = 1 << 7;
/// The bits of an update's first byte below [`U_SIGNAL`].
pub(crate) const U_SIGNAL_BITS: i32 = U_SIGNAL - 1;

/// How far a sound's entity is shifted above its channel, `S_StopSound(i>>3, i&7)`.
pub(crate) const SOUND_CHANNEL_SHIFT: i32 = 3;
/// A sound's channel bits, below its entity.
pub(crate) const SOUND_CHANNEL_MASK: i32 = (1 << SOUND_CHANNEL_SHIFT) - 1;

/// A particle effect's direction step, `MSG_ReadChar ()*(1.0/16)` (`R_ParseParticleEffect`).
pub(crate) const PARTICLE_DIRECTION_STEP: f64 = 1.0 / 16.0;
/// The count byte that means an explosion, `if (msgcount == 255) count = 1024;`.
pub(crate) const PARTICLE_EXPLOSION_MARKER: i32 = 255;

/// The bits of a byte, by which an update's second bits byte is shifted (`i<<8`).
pub(crate) const BYTE_BITS: i32 = 8;
/// A short read as unsigned, `(unsigned short) MSG_ReadShort ()` (CLIENT-9.6, CLIENT-9.7).
pub(crate) const SHORT_BITS: i32 = 0xffff;

/// The low byte a FitzQuake high byte joins (CLIENT-9.3).
pub(crate) const LOW_BYTE: i32 = 0xff;
/// `MSG_ReadChar ()*16`: a velocity byte's step.
pub(crate) const VELOCITY_STEP: i32 = 16;

/// `MSG_ReadByte () / 64.0`: a sound's attenuation step.
pub(crate) const SOUND_ATTENUATION_STEP: f64 = 64.0;
/// `volume/255.0`: a sound's volume byte at full.
pub(crate) const SOUND_VOLUME_FULL: f64 = 255.0;
pub(crate) const SVC_NOP: i32 = 1;
pub(crate) const SVC_DISCONNECT: i32 = 2;
pub(crate) const SVC_UPDATESTAT: i32 = 3;
pub(crate) const SVC_VERSION: i32 = 4;
pub(crate) const SVC_SETVIEW: i32 = 5;
pub(crate) const SVC_SOUND: i32 = 6;
pub(crate) const SVC_TIME: i32 = 7;
pub(crate) const SVC_PRINT: i32 = 8;
pub(crate) const SVC_STUFFTEXT: i32 = 9;
pub(crate) const SVC_SETANGLE: i32 = 10;
pub(crate) const SVC_SERVERINFO: i32 = 11;
pub(crate) const SVC_LIGHTSTYLE: i32 = 12;
pub(crate) const SVC_UPDATENAME: i32 = 13;
pub(crate) const SVC_UPDATEFRAGS: i32 = 14;
pub(crate) const SVC_CLIENTDATA: i32 = 15;
pub(crate) const SVC_STOPSOUND: i32 = 16;
pub(crate) const SVC_UPDATECOLORS: i32 = 17;
pub(crate) const SVC_PARTICLE: i32 = 18;
pub(crate) const SVC_DAMAGE: i32 = 19;
pub(crate) const SVC_SPAWNSTATIC: i32 = 20;
pub(crate) const SVC_SPAWNBASELINE: i32 = 22;
pub(crate) const SVC_TEMP_ENTITY: i32 = 23;
pub(crate) const SVC_SETPAUSE: i32 = 24;
pub(crate) const SVC_SIGNONNUM: i32 = 25;
pub(crate) const SVC_CENTERPRINT: i32 = 26;
pub(crate) const SVC_KILLEDMONSTER: i32 = 27;
pub(crate) const SVC_FOUNDSECRET: i32 = 28;
pub(crate) const SVC_SPAWNSTATICSOUND: i32 = 29;
pub(crate) const SVC_INTERMISSION: i32 = 30;
pub(crate) const SVC_FINALE: i32 = 31;
pub(crate) const SVC_CDTRACK: i32 = 32;
pub(crate) const SVC_SELLSCREEN: i32 = 33;
pub(crate) const SVC_CUTSCENE: i32 = 34;
/// `svc_achievement`, the rerelease's (RRE-2.3).
pub(crate) const SVC_ACHIEVEMENT: i32 = 52;

/// `svc_localsound`, the rerelease's (RRE-2.2).
pub(crate) const SVC_LOCALSOUND: i32 = 56;
/// `SND_LARGESOUND`: the sound index is a short (RRE-2.1).
pub(crate) const SND_LARGESOUND: i32 = 1 << 4;
pub(crate) const U_MOREBITS: i32 = 1 << 0;
pub(crate) const U_ORIGIN1: i32 = 1 << 1;
pub(crate) const U_ORIGIN2: i32 = 1 << 2;
pub(crate) const U_ORIGIN3: i32 = 1 << 3;
pub(crate) const U_ANGLE2: i32 = 1 << 4;
pub(crate) const U_STEP: i32 = 1 << 5;
pub(crate) const U_FRAME: i32 = 1 << 6;
pub(crate) const U_ANGLE1: i32 = 1 << 8;
pub(crate) const U_ANGLE3: i32 = 1 << 9;
pub(crate) const U_MODEL: i32 = 1 << 10;
pub(crate) const U_COLORMAP: i32 = 1 << 11;
pub(crate) const U_SKIN: i32 = 1 << 12;
pub(crate) const U_EFFECTS: i32 = 1 << 13;
pub(crate) const U_LONGENTITY: i32 = 1 << 14;
pub(crate) const SU_VIEWHEIGHT: i32 = 1 << 0;
pub(crate) const SU_IDEALPITCH: i32 = 1 << 1;
pub(crate) const SU_PUNCH1: i32 = 1 << 2;
pub(crate) const SU_VELOCITY1: i32 = 1 << 5;
pub(crate) const SU_ONGROUND: i32 = 1 << 10;
pub(crate) const SU_INWATER: i32 = 1 << 11;
pub(crate) const SU_WEAPONFRAME: i32 = 1 << 12;
pub(crate) const SU_ARMOR: i32 = 1 << 13;
pub(crate) const SU_WEAPON: i32 = 1 << 14;
pub(crate) const SND_VOLUME: i32 = 1;
pub(crate) const SND_ATTENUATION: i32 = 2;
pub(crate) const SND_PACKET_VOLUME: i32 = 255;
pub(crate) const SND_PACKET_ATTENUATION: f32 = 1.0;
