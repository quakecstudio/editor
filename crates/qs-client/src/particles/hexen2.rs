// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2005-2012 O.Sezer <sezero@users.sourceforge.net>
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/r_part.c, R_InitParticles, R_DarkFieldParticles, AllocParticle, R_ClearParticles, R_RunParticleEffect, R_RunParticleEffect2, R_RunParticleEffect3, R_RunParticleEffect4, R_ParticleExplosion, R_ColoredParticleExplosion, R_LavaSplash, R_TeleportSplash, R_RunQuakeEffect, R_SunStaffTrail, RiderParticle, GravityWellParticle, R_RocketTrail, R_RainEffect, R_SnowEffect, R_UpdateParticles
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/particle.h, ptype_t, rt_type_t, particle_t
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/mathlib.h, Q_sqrt, Q_rsqrt, _inl_VectorNormalizeFast, q_sincosrad

//! Hexen II's particle system (`docs/spec/hexen2.md`, H2-19): its own pool, types, colour
//! ramps, effects and movement, which share Quake's shape (PART) but not its numbers.
//!
//! Implements H2-19.

use core::f64::consts::PI;

use qc_vm::convert::{double_to_float, float_to_int, int_to_float};

use crate::models::{CLIENT_RAND_MAX, Random};
use crate::particles::PART_ABSOLUTE_MIN_PARTICLES;

/// `MAX_PARTICLES`, "default max # of particles at one time" (H2-19.1).
pub const H2_MAX_PARTICLES: usize = 7000;
/// `HX_FRAME_TIME`, a twentieth of a second, which the rider's and the gravity well's
/// particles step by (H2-19.10).
const HX_FRAME_TIME: f64 = 0.05;
/// `CONTENTS_EMPTY`, the leaf a snowflake may be in (H2-19.6).
const H2_CONTENTS_EMPTY: i32 = -1;
/// The zero vector: a particle at rest, and the rider's origin before one is set.
const ZERO_VECTOR: [f32; 3] = [0.0; 3];

/// `ramp1`, the explosion's colours (H2-19.10).
const H2_RAMP1: [i32; 8] = [416, 418, 420, 422, 424, 426, 428, 430];
/// `ramp2`, the second explosion's.
const H2_RAMP2: [i32; 8] = [388, 390, 392, 394, 396, 397, 398, 399];
/// `ramp3`, the fire's: six are given and the last two are 0.
const H2_RAMP3: [i32; 8] = [0x6d, 0x6b, 6, 5, 4, 3, 0, 0];
/// `ramp4`, the fireball's.
const H2_RAMP4: [i32; 16] = [
    416, 417, 418, 419, 420, 421, 422, 423, 424, 425, 426, 427, 428, 429, 430, 431,
];
/// `ramp5`, the ice's.
const H2_RAMP5: [i32; 16] = [
    400, 401, 402, 403, 404, 405, 406, 407, 408, 409, 410, 411, 412, 413, 414, 415,
];
/// `ramp6`, the spit's, the spell's start and the sunstaff's.
const H2_RAMP6: [i32; 16] = [
    256, 257, 258, 259, 260, 261, 262, 263, 264, 265, 266, 267, 268, 269, 270, 271,
];
/// `ramp7`, the spell's.
const H2_RAMP7: [i32; 16] = [
    384, 385, 386, 387, 388, 389, 390, 391, 392, 393, 394, 395, 396, 397, 398, 399,
];
/// `ramp8`, `pt_test`'s.
const H2_RAMP8: [i32; 16] = [
    175, 174, 173, 172, 171, 170, 169, 168, 167, 166, 13, 14, 15, 16, 17, 18,
];
/// `ramp9`, the set staff's: the second of the two, the first being commented out.
const H2_RAMP9: [i32; 16] = [
    416, 417, 418, 419, 420, 421, 422, 423, 424, 425, 426, 427, 428, 429, 430, 431,
];
/// `ramp10`, the mission pack's acid ball.
const H2_RAMP10: [i32; 16] = [
    432, 433, 434, 435, 436, 437, 438, 439, 440, 441, 442, 443, 444, 445, 446, 447,
];
/// `ramp11`, the acid ball's end.
const H2_RAMP11: [i32; 8] = [424, 425, 426, 427, 428, 429, 430, 431];
/// `ramp12`, the red fire's.
const H2_RAMP12: [i32; 8] = [136, 137, 138, 139, 140, 141, 142, 143];

/// `snow_active` and `snow_flurry`, which this host keeps at their defaults (H2-19.6,
/// H2-19.9).
const SNOW_ACTIVE: i32 = 1;
const SNOW_FLURRY: i32 = 1;

/// A time before any clock, which frees the particle on the next update.
const DEAD: f32 = -1.0;
/// The count `R_RunParticleEffect` takes as a rocket explosion (H2-19.2).
const EXPLOSION_COUNT: i32 = 1024;
/// An explosion particle's life, `cl.time + 5`, and its ramp's mask.
const EXPLOSION_LIFE: f32 = 5.0;
const RAMP_START_MASK: i32 = 3;
/// An explosion particle's offset, `(rand() & 31) - 16`, and its speed, `(rand() & 511) -
/// 256`.
const SCATTER_MASK: i32 = 31;
const SCATTER_CENTRE: i32 = 16;
const SCATTER_SPEED_MASK: i32 = 511;
const SCATTER_SPEED_CENTRE: i32 = 256;
/// `R_RunParticleEffect`: life `0.1 * (rand() % 5)`, colour `256 + 16 + 12 + (rand() & 3)`,
/// offset `(rand() & 15) - 8` and speed `dir * 15`.
const EFFECT_LIFE_STEPS: i32 = 5;
const EFFECT_LIFE_STEP: f64 = 0.1;
const EFFECT_COLOR: i32 = 284;
const EFFECT_COLOR_MASK: i32 = 3;
const JITTER_MASK: i32 = 15;
const JITTER_CENTRE: i32 = 8;
const EFFECT_SPEED: f32 = 15.0;
/// `R_RunParticleEffect2` to `4`: life 2 seconds; the second's offset `(rand() & 8) - 4`.
const REQUEST_LIFE: f32 = 2.0;
const BOX_JITTER_MASK: i32 = 8;
const BOX_JITTER_CENTRE: i32 = 4;
/// `R_ColoredParticleExplosion`'s life.
const COLORED_LIFE: f32 = 3.0;
/// The splashes' and the dark field's grid: from -16 to 16, the teleport's height -24 to 32
/// and the dark field's 0 to 32, cells of 4 and 8, each cell 8 units of direction.
const SPLASH_HALF: i32 = 16;
const TELEPORT_LOW: i32 = -24;
const TELEPORT_HIGH: i32 = 32;
const TELEPORT_STEP: usize = 4;
const FIELD_HIGH: i32 = 32;
const FIELD_STEP: usize = 8;
const SPLASH_CELL: i32 = 8;
/// The lava splash: life `2 + (rand() & 31) * 0.02`, colour `224 + (rand() & 7)`, its
/// upward direction 256 and its height `rand() & 63`.
const LAVA_LIFE: f64 = 2.0;
const LAVA_LIFE_MASK: i32 = 31;
const SPLASH_LIFE_STEP: f64 = 0.02;
const LAVA_COLOR: i32 = 224;
const LAVA_UP: f32 = 256.0;
const LAVA_HEIGHT_MASK: i32 = 63;
const COLOR_SPREAD_MASK: i32 = 7;
/// The teleport splash's and the dark field's life `0.2 + (rand() & 7) * 0.02`, and their
/// offset `rand() & 3`.
const FLASH_LIFE: f64 = 0.2;
const FLASH_LIFE_MASK: i32 = 7;
const FLASH_OFFSET_MASK: i32 = 3;
const TELEPORT_COLOR: i32 = 7;
/// The dark field's colour, `150 + (rand() % 6)`.
const DARK_COLOR: i32 = 150;
const DARK_COLORS: i32 = 6;
/// A splash particle's speed, `50 + (rand() & 63)`.
const SPLASH_SPEED: i32 = 50;
const SPLASH_SPEED_MASK: i32 = 63;
/// `R_RunQuakeEffect`: 100 particles living `0.3 * (rand() % 5)`, coloured `(rand() & 3) +
/// ((rand() % 3) * 16) + (13 * 16) + 256 + 11`, moving `(num * 40) - 20` across and `65 *
/// num + 80` up.
const QUAKE_PARTICLES: i32 = 100;
const QUAKE_LIFE_STEP: f64 = 0.3;
const QUAKE_BASE_COLOR: i32 = 475;
const QUAKE_ROWS: i32 = 3;
const PALETTE_ROW: i32 = 16;
const QUAKE_SPREAD: f32 = 40.0;
const QUAKE_SPREAD_CENTRE: f32 = 20.0;
const QUAKE_RISE: f32 = 65.0;
const QUAKE_RISE_BASE: f32 = 80.0;
/// `R_SunStaffTrail`: a particle every 10 units, its offset `(rand() & 3) - 2` and its
/// speed `(rand() % 10) - 5` across and `rand() % 10` up.
const SUNSTAFF_STEP: f32 = 10.0;
const SMALL_JITTER_MASK: i32 = 3;
const SMALL_JITTER_CENTRE: i32 = 2;
const DRIFT: i32 = 10;
const DRIFT_CENTRE: i32 = 5;
/// `RiderParticle` and `GravityWellParticle`: life 4, an angle `(rand() % 360) / (2 *
/// M_PI)`, a radius `300 + (rand() & 255)`, a height `(rand() & 255) - 30` and a speed
/// `(rand() & 255) - 127`; the rider's colour `256 + 16 + 15`, the well's `color + (rand() &
/// 15)`.
const SWIRL_LIFE: f32 = 4.0;
const DEGREES: i32 = 360;
const SWIRL_RADIUS: i32 = 300;
const BYTE_MASK: i32 = 255;
const SWIRL_HEIGHT_CENTRE: i32 = 30;
const SWIRL_SPEED_CENTRE: i32 = 127;
const RIDER_COLOR: i32 = 287;
const WELL_COLOR_MASK: i32 = 15;
/// `R_RainEffect`: a fall of `rand() % 956`, at least 256.
const RAIN_FALL: i32 = 956;
const RAIN_MIN_FALL: f32 = 256.0;
/// `R_SnowEffect`: a fall of `((rand() & 15) + 7) / 10` of the given, happy snow at `(rand()
/// & 0x7f) <= 1`, a flake's size, its colour, life 7 and 50 tries to start in the open.
const SNOW_FALL_MASK: i32 = 15;
const SNOW_FALL_BASE: i32 = 7;
const SNOW_FALL_SCALE: f32 = 10.0;
const HAPPY_MASK: i32 = 0x7f;
const HAPPY_ODDS: i32 = 1;
/// `p->count = 69`, "happy snow!".
pub const H2_HAPPY_SNOW: u8 = 69;
const FLUFFY_MASK: i32 = 31;
const FLUFFY_BASE: i32 = 10;
/// A plain flake's size, 10, a tenth of which is its scale (H2-19.12).
pub const H2_FLAKE: u8 = 10;
const MIXED_MASK: i32 = 3;
const DARK_FLAKE: i32 = 26;
const DARK_FLAKES: i32 = 5;
const BRIGHT_FLAKE: i32 = 18;
const BRIGHT_FLAKES: i32 = 12;
/// The first translucent colour, 256 (H2-19.12).
pub const H2_TRANSLUCENT: i32 = 256;
const SNOW_LIFE: f32 = 7.0;
const SNOW_TRIES: i32 = 50;
/// `R_RocketTrail`'s steps: 3 units, the ice's 15, the acid ball's 5 and 0.8 seconds.
const TRAIL_STEP: f32 = 3.0;
const ICE_STEP: f32 = 15.0;
const ACID_STEP: f32 = 5.0;
const ACID_LIFE: f32 = 0.8;
const TRAIL_LIFE: f32 = 2.0;
/// The trails' offsets: `(rand() % 6) - 3`, `(rand() % 48) - 24`, `(rand() % 10) - 5`.
const TRAIL_JITTER: i32 = 6;
const TRAIL_JITTER_CENTRE: i32 = 3;
const WIDE_JITTER: i32 = 48;
const WIDE_JITTER_CENTRE: i32 = 24;
/// `p->org[2] += 2; // compensate for model`.
const MODEL_LIFT: f32 = 2.0;
/// Blood, `134 + (rand() & 7)`; the bloodshot's `136 + (rand() & 5)`.
const BLOOD_COLOR: i32 = 134;
const BLOODSHOT_COLOR: i32 = 136;
const BLOODSHOT_MASK: i32 = 5;
/// Tracers: life 0.5, the first's colour `130 + (rand() & 6)`, the second's `230 +
/// ((tracercount & 4) << 1)`, and their speed 30.
const TRACER_LIFE: f32 = 0.5;
const TRACER_COLOR: i32 = 130;
const TRACER_MASK: i32 = 6;
const TRACER2_COLOR: i32 = 230;
const TRACER_BRIGHT: i32 = 4;
const TRACER_SPEED: f32 = 30.0;
/// The voor trail: `9*16 + 8 + (rand() & 3)`, life 0.3.
const VOOR_COLOR: i32 = 152;
const VOOR_LIFE: f32 = 0.3;
/// The fireball's speed `(rand() % 200) - 100`, the acid ball's `(rand() % 40) - 20` and life
/// 0.5, the ice's `(rand() % 16) - 8` across and `(rand() % 20) - 40` up.
const FIREBALL_SPEED: i32 = 200;
const FIREBALL_SPEED_CENTRE: i32 = 100;
const ACID_SPEED: i32 = 40;
const ACID_SPEED_CENTRE: i32 = 20;
const ACID_PARTICLE_LIFE: f32 = 0.5;
const ICE_SPEED: i32 = 16;
const ICE_SPEED_CENTRE: i32 = 8;
const ICE_FALL: i32 = 20;
const ICE_FALL_CENTRE: i32 = 40;
/// The spell's speed back along the trail.
const SPELL_SPEED: f32 = -10.0;
/// The vorpal missile's colour `44 + (rand() & 3) + 256`.
const VORPAL_COLOR: i32 = 300;
/// The set staff's offset up `(rand() % 10) - 5` and speed `(rand() & 7) - 4`.
const SETSTAFF_SPEED_MASK: i32 = 7;
const SETSTAFF_SPEED_CENTRE: i32 = 4;
/// The magic missile's colour `148 + (rand() & 11)`, the bone shard's `368 + (rand() & 16)`,
/// both falling `-((rand() & 15) + 8)`.
const MISSILE_COLOR: i32 = 148;
const MISSILE_COLOR_MASK: i32 = 11;
const BONE_COLOR: i32 = 368;
const BONE_COLOR_MASK: i32 = 16;
const MISSILE_FALL_BASE: i32 = 8;
/// The scarab's colour `250 + (rand() & 3)`, offset `rand() & 7` and fall `-(rand() & 7)`.
const SCARAB_COLOR: i32 = 250;
const SCARAB_MASK: i32 = 7;

/// `R_UpdateParticles`' rates per second and gravity's share (H2-19.9).
const RATE1: f32 = 5.0;
const RATE2: f32 = 10.0;
const RATE3: f32 = 15.0;
const RATE4: f32 = 20.0;
const GRAVITY_SCALE: f64 = 0.05;
const GRAVITY2_SCALE: f64 = 0.025;
const GROWTH: f32 = 4.0;
/// The rain's four steps of a thousandth of its velocity, then the rest of the frame less
/// 0.004.
const RAIN_STEPS: usize = 4;
const RAIN_STEP: f64 = 0.001;
const RAIN_REST: f64 = 0.004;
/// A snowflake: `256 + 31` the most translucent white; the fade's steps of 7; the flurry at
/// `rand() & 31`, 30 units, its up at `rand() & 7` or above 10; the melt at 0.2 of the step
/// with 6 tries.
const SNOW_GONE: f32 = 287.0;
const SNOW_FADE_STEPS: f32 = 7.0;
const FLURRY_MASK: i32 = 31;
const FLURRY_SPEED: f64 = 30.0;
const FLURRY_UP_MASK: i32 = 7;
const FLURRY_UP_SPEED: f32 = 10.0;
const MELT_STEP: f64 = 0.2;
const MELT_TRIES: i32 = 6;
/// Where each ramp ends.
const FIRE_RAMP_END: i32 = 6;
const EXPLODE_RAMP_END: i32 = 8;
const LONG_RAMP_END: i32 = 16;
/// The acid ball's ramp: 1.4 times the fourth rate, `ramp10` to 15 and `ramp11` to 23.
const ACID_RATE: f64 = 1.4;
const ACID_SECOND_RAMP: i32 = 15;
const ACID_RAMP_END: i32 = 23;
/// `pt_test`: 1.3 up a frame, ended at ramp 13 or past 10 when slower than 20 up.
const TEST_LIFT: f64 = 1.3;
const TEST_RAMP_END: i32 = 13;
const TEST_SLOW_RAMP: i32 = 10;
const TEST_SLOW: i32 = 20;
/// `pt_quake`'s spread, 1.05, and its gravity, 4 times.
const QUAKE_SPREAD_RATE: f64 = 1.05;
const FAST_GRAVITY: f32 = 4.0;
/// The rider's 50 steps to `256 + 16 + 16 - (ramp / (50/16))`, the well's 35.
const RIDER_STEPS: i32 = 50;
const RIDER_COLOR_TOP: f32 = 288.0;
const RIDER_COLOR_STEP: f32 = 3.0;
const WELL_STEPS: i32 = 35;
/// The vorpal particle dies at `37 + 256` or below.
const VORPAL_END: i32 = 293;
/// The set staff's spread, 1.08 a frame.
const SETSTAFF_SPREAD: f64 = 1.08;
/// The red fire: its ramp 3 a second to 8, `ramp12 + 256`, slowing to 0.9 and rising half of
/// gravity.
const REDFIRE_RATE: f32 = 3.0;
const REDFIRE_SLOW: f64 = 0.9;
const HALF: f32 = 2.0;
/// Where smoke starts on the fire ramp, `(rand() & 3) + 2`.
const SMOKE_RAMP_START: f32 = 2.0;
/// The magic missile's floor colour and its end; the bone shard's and the scarab's ends.
const MISSILE_FLOOR: f32 = 149.0;
const MISSILE_END: i32 = 16;
const BONE_END: i32 = 368;
const SCARAB_END: i32 = 250;
/// `pt_darken`: dies on reaching 16 to 224 by 16, with 192 and 200 stepping by 8.
const DARKEN_END: f32 = 224.0;
const DARKEN_STEP: f32 = 16.0;
const DARKEN_HALF_STEP: f32 = 8.0;
const DARKEN_SHORT: [f32; 2] = [192.0, 200.0];

/// `ptype_t`, how a Hexen II particle moves and recolours (H2-19.9, H2-19.10), in its
/// order: a byte from the server is one of these by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hexen2ParticleType {
    /// `pt_static`, and any number past `pt_redfire`, which no case names.
    Static,
    Grav,
    FastGrav,
    SlowGrav,
    Fire,
    Explode,
    Explode2,
    Blob,
    Blob2,
    Rain,
    ColoredExplode,
    ColoredExplode2,
    Spit,
    Fireball,
    Ice,
    Spell,
    Test,
    Quake,
    /// `pt_rd`, "rider's death".
    RiderDeath,
    Vorpal,
    SetStaff,
    MagicMissile,
    BoneShard,
    Scarab,
    AcidBall,
    Darken,
    Snow,
    GravityWell,
    RedFire,
}

impl Hexen2ParticleType {
    /// Each type in `ptype_t`'s order.
    const ALL: [Self; 29] = [
        Self::Static,
        Self::Grav,
        Self::FastGrav,
        Self::SlowGrav,
        Self::Fire,
        Self::Explode,
        Self::Explode2,
        Self::Blob,
        Self::Blob2,
        Self::Rain,
        Self::ColoredExplode,
        Self::ColoredExplode2,
        Self::Spit,
        Self::Fireball,
        Self::Ice,
        Self::Spell,
        Self::Test,
        Self::Quake,
        Self::RiderDeath,
        Self::Vorpal,
        Self::SetStaff,
        Self::MagicMissile,
        Self::BoneShard,
        Self::Scarab,
        Self::AcidBall,
        Self::Darken,
        Self::Snow,
        Self::GravityWell,
        Self::RedFire,
    ];

    /// `(ptype_t) MSG_ReadByte ()` (H2-19.3): a number past the last moves as `pt_static`,
    /// which no case of the update names either.
    #[must_use]
    pub fn of(number: i32) -> Self {
        usize::try_from(number)
            .ok()
            .and_then(|n| Self::ALL.get(n))
            .copied()
            .unwrap_or(Self::Static)
    }
}

/// `rt_type_t`, `R_RocketTrail`'s kinds (H2-19.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hexen2Trail {
    RocketTrail,
    Smoke,
    Blood,
    Tracer,
    SlightBlood,
    Tracer2,
    VoorTrail,
    Fireball,
    Ice,
    Spit,
    Spell,
    Vorpal,
    SetStaff,
    MagicMissile,
    BoneShard,
    Scarab,
    AcidBall,
    Bloodshot,
}

impl Hexen2Trail {
    /// The units between its particles, and the step its start takes after each, `size` and
    /// `dist` (H2-19.8): the spit's 1 and 1, the ice's 15 and 15, the acid ball's 5 and 1,
    /// and any other's 3 and 3.
    fn spacing(self) -> (f32, f32) {
        match self {
            Self::Spit => (1.0, 1.0),
            Self::Ice => (ICE_STEP, ICE_STEP),
            Self::AcidBall => (ACID_STEP, 1.0),
            _ => (TRAIL_STEP, TRAIL_STEP),
        }
    }
}

/// `SFL_*`, a snow effect's flags (H2-19.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SnowFlags(u8);

impl SnowFlags {
    /// `SFL_FLUFFY`, "All largish flakes".
    pub const FLUFFY: Self = Self(1);
    /// `SFL_MIXED`, "Mixed flakes".
    pub const MIXED: Self = Self(2);
    /// `SFL_HALF_BRIGHT`, "All flakes start darker".
    pub const HALF_BRIGHT: Self = Self(4);
    /// `SFL_NO_MELT`, "Flakes don't melt when his surface, just go away".
    pub const NO_MELT: Self = Self(8);
    /// `SFL_IN_BOUNDS`, "Flakes cannot leave the bounds of their box".
    pub const IN_BOUNDS: Self = Self(16);
    /// `SFL_NO_TRANS`, "All flakes start non-translucent".
    pub const NO_TRANS: Self = Self(32);

    /// The flags of the byte `bits`.
    #[must_use]
    pub const fn new(bits: u8) -> Self {
        Self(bits)
    }

    /// Whether `flag` is set.
    #[must_use]
    pub const fn has(self, flag: Self) -> bool {
        self.0 & flag.0 != 0
    }
}

/// One Hexen II particle, `particle_t` (H2-19.1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hexen2Particle {
    /// `org`.
    pub origin: [f32; 3],
    /// `vel`.
    pub velocity: [f32; 3],
    /// `color`, a float: below 256 the palette's, 256 to 511 the translucent table's.
    pub color: f32,
    /// `ramp`.
    pub ramp: f32,
    /// `die`, on the client clock.
    pub die: f32,
    /// `type`.
    pub kind: Hexen2ParticleType,
    /// A snowflake's box, `min_org` and `max_org`.
    pub min_org: [f32; 3],
    pub max_org: [f32; 3],
    /// A snowflake's size, `count`.
    pub count: u8,
    /// A snowflake's flags.
    pub flags: SnowFlags,
}

impl Hexen2Particle {
    /// A particle with every field 0, the fields an effect does not set as a fresh one has
    /// them (H2-19.1).
    const ZERO: Self = Self {
        origin: [0.0; 3],
        velocity: [0.0; 3],
        color: 0.0,
        ramp: 0.0,
        die: 0.0,
        kind: Hexen2ParticleType::Static,
        min_org: [0.0; 3],
        max_org: [0.0; 3],
        count: 0,
        flags: SnowFlags(0),
    };

    /// `ramp` into `table` at `(int)p->ramp`, as C indexes it; 0 past the table.
    fn ramp_color(&self, table: &[i32]) -> f32 {
        let at = usize::try_from(float_to_int(self.ramp)).ok();
        int_to_float(at.and_then(|i| table.get(i)).copied().unwrap_or(0))
    }

    /// The update of one frame for its type (H2-19.10), after it moved.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per ptype_t, in R_UpdateParticles' order, reads best whole"
    )]
    fn step(&mut self, frame: &Frame) {
        let ramp = |p: &Self| float_to_int(p.ramp);
        match self.kind {
            Hexen2ParticleType::Static
            | Hexen2ParticleType::Blob
            | Hexen2ParticleType::Blob2
            | Hexen2ParticleType::Rain
            | Hexen2ParticleType::Snow => {}
            Hexen2ParticleType::Fire => {
                self.ramp += frame.time1;
                if ramp(self) >= FIRE_RAMP_END {
                    self.die = DEAD;
                } else {
                    self.color = self.ramp_color(&H2_RAMP3);
                }
                self.velocity[2] += frame.grav;
            }
            Hexen2ParticleType::Explode => {
                self.ramp += frame.time2;
                if ramp(self) >= EXPLODE_RAMP_END {
                    self.die = DEAD;
                } else {
                    self.color = self.ramp_color(&H2_RAMP1);
                }
                self.velocity = self.velocity.map(|v| v + v * frame.dvel);
                self.velocity[2] -= frame.grav;
            }
            Hexen2ParticleType::Explode2 => {
                self.ramp += frame.time3;
                if ramp(self) >= EXPLODE_RAMP_END {
                    self.die = DEAD;
                } else {
                    self.color = self.ramp_color(&H2_RAMP2);
                }
                self.velocity = self.velocity.map(|v| v - v * frame.frametime);
                self.velocity[2] -= frame.grav;
            }
            Hexen2ParticleType::ColoredExplode => {
                self.ramp += frame.time2;
                if ramp(self) >= EXPLODE_RAMP_END {
                    self.die = DEAD;
                } else if frame.time2 != 0.0 {
                    self.color -= 1.0;
                }
                self.velocity = self.velocity.map(|v| v + v * frame.dvel);
                self.velocity[2] -= frame.grav;
            }
            Hexen2ParticleType::ColoredExplode2 => {
                self.ramp += frame.time3;
                if ramp(self) >= EXPLODE_RAMP_END {
                    self.die = DEAD;
                } else if frame.time3 != 0.0 {
                    self.color -= 2.0;
                }
                self.velocity = self.velocity.map(|v| v - v * frame.frametime);
                self.velocity[2] -= frame.grav;
            }
            Hexen2ParticleType::Grav | Hexen2ParticleType::SlowGrav => {
                self.velocity[2] -= frame.grav;
            }
            Hexen2ParticleType::FastGrav => self.velocity[2] -= frame.grav * FAST_GRAVITY,
            Hexen2ParticleType::Fireball => self.run_ramp(frame.time3, &H2_RAMP4),
            Hexen2ParticleType::AcidBall => {
                self.ramp =
                    double_to_float(f64::from(self.ramp) + f64::from(frame.time4) * ACID_RATE);
                let at = ramp(self);
                if at >= ACID_RAMP_END {
                    self.die = DEAD;
                } else if at >= ACID_SECOND_RAMP {
                    let index = usize::try_from(at.wrapping_sub(ACID_SECOND_RAMP)).ok();
                    let color = index.and_then(|i| H2_RAMP11.get(i)).copied();
                    self.color = int_to_float(color.unwrap_or(0));
                } else {
                    self.color = self.ramp_color(&H2_RAMP10);
                }
                self.velocity[2] -= frame.grav;
            }
            Hexen2ParticleType::Spit => self.run_ramp(frame.time3, &H2_RAMP6),
            Hexen2ParticleType::Ice => {
                self.run_ramp(frame.time4, &H2_RAMP5);
                self.velocity[2] -= frame.grav;
            }
            Hexen2ParticleType::Spell => self.run_ramp(frame.time2, &H2_RAMP7),
            Hexen2ParticleType::Test => {
                self.velocity[2] = double_to_float(f64::from(self.velocity[2]) + TEST_LIFT);
                self.ramp += frame.time3;
                let at = ramp(self);
                if at >= TEST_RAMP_END
                    || (at > TEST_SLOW_RAMP && float_to_int(self.velocity[2]) < TEST_SLOW)
                {
                    self.die = DEAD;
                } else {
                    self.color = self.ramp_color(&H2_RAMP8);
                }
            }
            Hexen2ParticleType::Quake => {
                for v in self.velocity.iter_mut().take(2) {
                    *v = double_to_float(f64::from(*v) * QUAKE_SPREAD_RATE);
                }
                self.velocity[2] -= frame.grav * FAST_GRAVITY;
            }
            Hexen2ParticleType::RiderDeath => {
                if frame.frametime != 0.0 {
                    self.swirl(frame, RIDER_STEPS);
                    self.color = RIDER_COLOR_TOP - self.ramp / RIDER_COLOR_STEP;
                }
            }
            Hexen2ParticleType::GravityWell => {
                if frame.frametime != 0.0 {
                    self.swirl(frame, WELL_STEPS);
                }
            }
            Hexen2ParticleType::Vorpal => {
                self.color -= 1.0;
                if float_to_int(self.color) <= VORPAL_END {
                    self.die = DEAD;
                }
            }
            Hexen2ParticleType::SetStaff => {
                self.run_ramp(frame.time1, &H2_RAMP9);
                let spread = SETSTAFF_SPREAD * f64::from(frame.percent);
                for v in self.velocity.iter_mut().take(2) {
                    *v = double_to_float(f64::from(*v) * spread);
                }
                self.velocity[2] -= frame.grav2;
            }
            Hexen2ParticleType::RedFire => {
                self.ramp += frame.frametime * REDFIRE_RATE;
                if ramp(self) >= EXPLODE_RAMP_END {
                    self.die = DEAD;
                } else {
                    self.color = self.ramp_color(&H2_RAMP12) + int_to_float(H2_TRANSLUCENT);
                }
                for v in self.velocity.iter_mut().take(2) {
                    *v = double_to_float(f64::from(*v) * REDFIRE_SLOW);
                }
                self.velocity[2] += frame.grav / HALF;
            }
            Hexen2ParticleType::MagicMissile => {
                self.color -= 1.0;
                if float_to_int(self.color) < float_to_int(MISSILE_FLOOR) {
                    self.color = MISSILE_FLOOR;
                }
                self.ramp += frame.time1;
                if ramp(self) > MISSILE_END {
                    self.die = DEAD;
                }
            }
            Hexen2ParticleType::BoneShard => self.fade_to(BONE_END),
            Hexen2ParticleType::Scarab => self.fade_to(SCARAB_END),
            Hexen2ParticleType::Darken => {
                self.velocity[2] -= frame.grav;
                self.color -= 1.0;
                let mut colindex = 0.0;
                while colindex < DARKEN_END {
                    colindex += if DARKEN_SHORT.contains(&colindex) {
                        DARKEN_HALF_STEP
                    } else {
                        DARKEN_STEP
                    };
                    #[expect(clippy::float_cmp, reason = "spec H2-19.10: `p->color == colindex`")]
                    if self.color == colindex {
                        self.die = DEAD;
                    }
                }
            }
        }
    }

    /// A ramp of 16 run at `rate`: past its end the particle dies, else takes its colour.
    fn run_ramp(&mut self, rate: f32, table: &[i32; 16]) {
        self.ramp += rate;
        if float_to_int(self.ramp) >= LONG_RAMP_END {
            self.die = DEAD;
        } else {
            self.color = self.ramp_color(table);
        }
    }

    /// The bone shard and the scarab: a colour down a frame, dying below `end`.
    fn fade_to(&mut self, end: i32) {
        self.color -= 1.0;
        if float_to_int(self.color) < end {
            self.die = DEAD;
        }
    }

    /// `pt_rd` and `pt_gravwell` (H2-19.10): the ramp up by `percent`, at most `steps`, and a
    /// pull of `1 / (steps + 1 - ramp)` of the way to `rider_origin`.
    fn swirl(&mut self, frame: &Frame, steps: i32) {
        self.ramp += frame.percent;
        if float_to_int(self.ramp) > steps {
            self.ramp = int_to_float(steps);
            self.die = DEAD;
        }
        let pull = 1.0 / (int_to_float(steps.wrapping_add(1)) - self.ramp);
        for (o, r) in self.origin.iter_mut().zip(frame.rider_origin) {
            *o += (r - *o) * pull;
        }
    }

    /// A snowflake's move (H2-19.9): a still flake fades a step every 7 frames and goes once
    /// it is the most translucent white; a moving one, with the flurry on, turns at random
    /// 31 times in 32, keeping its speed; then moves, and dies leaving its box, or in a
    /// leaf that is not empty dies or melts.
    fn fall(&mut self, rand: &mut dyn Random, frametime: f32, contents: LeafContents<'_>) {
        let still = self.velocity == ZERO_VECTOR;
        if still {
            #[expect(
                clippy::float_cmp_const,
                reason = "spec H2-19.9: `p->color == 256 + 31`"
            )]
            if self.color == SNOW_GONE {
                self.die = DEAD;
            } else {
                self.ramp += 1.0;
                if self.ramp >= SNOW_FADE_STEPS {
                    self.color += 1.0;
                    self.ramp = 0.0;
                }
            }
            return;
        }
        if SNOW_FLURRY == 1 && rand.rand() & FLURRY_MASK != 0 {
            let [vx, vy, vz] = self.velocity;
            let speed = q_sqrt(vx * vx + vy * vy + vz * vz);
            let turn = |rand: &mut dyn Random, v: f32| {
                let r = f64::from(rand.rand()) * (2.0 / f64::from(CLIENT_RAND_MAX));
                double_to_float(f64::from(v) + (r - 1.0) * FLURRY_SPEED)
            };
            let x = turn(rand, vx);
            let y = turn(rand, vy);
            let z = if rand.rand() & FLURRY_UP_MASK != 0 || vz > FLURRY_UP_SPEED {
                turn(rand, vz)
            } else {
                vz
            };
            let (dir, _) = normalize_fast([x, y, z]);
            self.velocity = dir.map(|d| d * speed);
        }
        let diff = self.velocity.map(|v| v * frametime);
        for (o, d) in self.origin.iter_mut().zip(diff) {
            *o += d;
        }
        if self.flags.has(SnowFlags::IN_BOUNDS) {
            let outside = self
                .origin
                .iter()
                .zip(self.min_org.iter().zip(self.max_org))
                .any(|(&o, (&low, high))| o < low || o > high);
            if outside {
                self.die = DEAD;
            }
            return;
        }
        if contents(self.origin) == H2_CONTENTS_EMPTY {
            return;
        }
        if self.flags.has(SnowFlags::NO_MELT) {
            self.die = DEAD;
            return;
        }
        self.velocity = diff.map(|d| double_to_float(f64::from(d) * MELT_STEP));
        let mut tries = MELT_TRIES;
        while contents(self.origin) != H2_CONTENTS_EMPTY {
            for (o, v) in self.origin.iter_mut().zip(self.velocity) {
                *o -= v;
            }
            tries = tries.wrapping_sub(1);
            if tries == 0 {
                self.die = DEAD;
                break;
            }
        }
        self.velocity = ZERO_VECTOR;
        self.ramp = 0.0;
    }
}

/// The numbers `R_UpdateParticles` works out once a frame (H2-19.9).
struct Frame {
    frametime: f32,
    time1: f32,
    time2: f32,
    time3: f32,
    time4: f32,
    grav: f32,
    grav2: f32,
    dvel: f32,
    percent: f32,
    rider_origin: [f32; 3],
}

/// What stops a Hexen II effect as it would stop uHexen2 (H2-19.6, H2-19.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hexen2ParticleError {
    /// `rand() % holdint` with a box under one unit across: C's division by 0.
    EmptyBox,
    /// `rand() % (radius * 2)` with a radius of 0.
    ZeroRadius,
    /// `Sys_Error ("Snow entity top plane is not in an empty area (sorry!)")`.
    SnowTop,
}

impl core::fmt::Display for Hexen2ParticleError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::EmptyBox => "an effect's box is less than a unit across",
            Self::ZeroRadius => "an explosion's radius is 0",
            Self::SnowTop => "Snow entity top plane is not in an empty area (sorry!)",
        })
    }
}

/// The contents of the world's leaf at a point, `Mod_PointInLeaf (p, cl.worldmodel)->contents`.
pub(crate) type LeafContents<'a> = &'a dyn Fn([f32; 3]) -> i32;

/// Hexen II's particle pool (H2-19.1): the live particles, oldest first, the newest being
/// first in id's list; `tracercount` and `rider_origin`, which outlive a new map.
#[derive(Clone, Debug, PartialEq)]
pub struct Hexen2Particles {
    active: Vec<Hexen2Particle>,
    capacity: usize,
    tracercount: i32,
    rider_origin: [f32; 3],
}

impl Default for Hexen2Particles {
    fn default() -> Self {
        Self::new(H2_MAX_PARTICLES)
    }
}

/// `rand() * (1.0 / RAND_MAX)` kept in a float.
fn unit(rand: &mut dyn Random) -> f32 {
    double_to_float(f64::from(rand.rand()) * (1.0 / f64::from(CLIENT_RAND_MAX)))
}

/// `rand() % n`, for an `n` that is not 0.
fn rem(rand: &mut dyn Random, n: i32) -> i32 {
    rand.rand().checked_rem(n).unwrap_or(0)
}

/// `(rand() & mask) - centre`.
fn masked(rand: &mut dyn Random, mask: i32, centre: i32) -> i32 {
    (rand.rand() & mask).wrapping_sub(centre)
}

/// `Q_sqrt`, uHexen2's estimate from the float's bits (H2-19.11).
pub(crate) fn q_sqrt(x: f32) -> f32 {
    const EXPONENT_ONE: u32 = 1 << 23;
    const BIAS: u32 = 1 << 29;
    let bits = (x.to_bits().wrapping_sub(EXPONENT_ONE) >> 1).wrapping_add(BIAS);
    f32::from_bits(bits)
}

/// `Q_rsqrt`, the fast inverse square root with one Newton step (H2-19.11).
fn q_rsqrt(x: f32) -> f32 {
    const MAGIC: u32 = 0x5f37_59df;
    const THREE_HALVES: f32 = 1.5;
    const HALF_X: f32 = 0.5;
    let y = f32::from_bits(MAGIC.wrapping_sub(x.to_bits() >> 1));
    y * (THREE_HALVES - (x * HALF_X * y * y))
}

/// `VectorNormalizeFast (v)` (H2-19.11): `v` times `Q_rsqrt` of its dot product, and
/// `Q_sqrt` of it as the length.
pub(crate) fn normalize_fast(v: [f32; 3]) -> ([f32; 3], f32) {
    let [x, y, z] = v;
    let d = x * x + y * y + z * z;
    let inverse = q_rsqrt(d);
    (v.map(|c| c * inverse), q_sqrt(d))
}

/// `q_sincosrad (ang, ...)` of the GL build: the double sine and cosine of the float angle,
/// each kept in a float.
pub(crate) fn sin_cos(angle: f32) -> (f32, f32) {
    let a = f64::from(angle);
    (double_to_float(a.sin()), double_to_float(a.cos()))
}

/// `cl.time + <double>`, kept in a float.
fn later(time: f32, by: f64) -> f32 {
    double_to_float(f64::from(time) + by)
}

impl Hexen2Particles {
    /// `R_InitParticles`: a pool of `capacity`, `-particles`'s, at least
    /// `ABSOLUTE_MIN_PARTICLES` (H2-19.1).
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            active: Vec::new(),
            capacity: capacity.max(PART_ABSOLUTE_MIN_PARTICLES),
            tracercount: 0,
            rider_origin: ZERO_VECTOR,
        }
    }

    /// `R_ClearParticles`: every particle freed; `tracercount` and `rider_origin`, which are
    /// not the pool's, kept (H2-19.1).
    pub fn clear(&mut self) {
        self.active.clear();
    }

    /// The live particles, oldest first.
    #[must_use]
    pub fn active(&self) -> &[Hexen2Particle] {
        &self.active
    }

    /// `rider_origin`, where the rider's and the gravity well's particles are pulled.
    #[must_use]
    pub const fn rider_origin(&self) -> [f32; 3] {
        self.rider_origin
    }

    /// `AllocParticle` (H2-19.1): a fresh particle at the head of the list, `None` when the
    /// pool is full.
    fn alloc(&mut self) -> Option<&mut Hexen2Particle> {
        if self.active.len() >= self.capacity {
            return None;
        }
        self.active.push(Hexen2Particle::ZERO);
        self.active.last_mut()
    }

    /// An explosion particle of `R_ParticleExplosion` or `R_RunParticleEffect`'s 1024
    /// (H2-19.2, H2-19.4): `i & 1` the first explode, else the second.
    fn explosion_particle(
        p: &mut Hexen2Particle,
        rand: &mut dyn Random,
        time: f32,
        i: i32,
        org: [f32; 3],
    ) {
        p.die = time + EXPLOSION_LIFE;
        p.color = int_to_float(H2_RAMP1[0]);
        p.ramp = int_to_float(rand.rand() & RAMP_START_MASK);
        p.kind = if i & 1 != 0 {
            Hexen2ParticleType::Explode
        } else {
            Hexen2ParticleType::Explode2
        };
        for ((o, v), base) in p.origin.iter_mut().zip(p.velocity.iter_mut()).zip(org) {
            *o = base + int_to_float(masked(rand, SCATTER_MASK, SCATTER_CENTRE));
            *v = int_to_float(masked(rand, SCATTER_SPEED_MASK, SCATTER_SPEED_CENTRE));
        }
    }

    /// `R_RunParticleEffect (org, dir, color, count)` (H2-19.2): `color` unused, every
    /// particle `256 + 16 + 12 + (rand() & 3)`; a count of 1024 is a rocket explosion.
    pub fn run_effect(
        &mut self,
        rand: &mut dyn Random,
        time: f32,
        org: [f32; 3],
        dir: [f32; 3],
        count: i32,
    ) {
        for i in 0..count.max(0) {
            let Some(p) = self.alloc() else { return };
            if count == EXPLOSION_COUNT {
                Self::explosion_particle(p, rand, time, i, org);
                continue;
            }
            let steps = rem(rand, EFFECT_LIFE_STEPS);
            p.die = later(time, EFFECT_LIFE_STEP * f64::from(steps));
            p.color = int_to_float(EFFECT_COLOR.wrapping_add(rand.rand() & EFFECT_COLOR_MASK));
            p.kind = Hexen2ParticleType::SlowGrav;
            for ((o, v), (base, d)) in p
                .origin
                .iter_mut()
                .zip(p.velocity.iter_mut())
                .zip(org.into_iter().zip(dir))
            {
                *o = base + int_to_float(masked(rand, JITTER_MASK, JITTER_CENTRE));
                *v = d * EFFECT_SPEED;
            }
        }
    }

    /// The particles of `R_RunParticleEffect2` to `4` (H2-19.3): `count` of type `effect`
    /// and colour `color` living 2 seconds, each axis's offset from `jitter` and speed from
    /// `speed (axis, num)`, `num` a fresh `rand() * (1.0 / RAND_MAX)` drawn first.
    fn requested(
        &mut self,
        rand: &mut dyn Random,
        (time, org, color, effect, count): (f32, [f32; 3], i32, i32, i32),
        jitter: (i32, i32),
        speed: &dyn Fn(usize, f32) -> f32,
    ) {
        let (mask, centre) = jitter;
        for _ in 0..count.max(0) {
            let Some(p) = self.alloc() else { return };
            p.die = time + REQUEST_LIFE;
            p.color = int_to_float(color);
            p.kind = Hexen2ParticleType::of(effect);
            p.ramp = 0.0;
            for (axis, ((o, v), base)) in p
                .origin
                .iter_mut()
                .zip(p.velocity.iter_mut())
                .zip(org)
                .enumerate()
            {
                let num = unit(rand);
                *o = base + int_to_float(masked(rand, mask, centre));
                *v = speed(axis, num);
            }
        }
    }

    /// `R_RunParticleEffect2 (org, dmin, dmax, color, effect, count)`, `svc_particle2`
    /// (H2-19.3): each speed `dmin + (dmax - dmin) * num`, the offset `(rand() & 8) - 4`.
    pub fn run_effect2(
        &mut self,
        rand: &mut dyn Random,
        (time, org): (f32, [f32; 3]),
        (dmin, dmax): ([f32; 3], [f32; 3]),
        (color, effect, count): (i32, i32, i32),
    ) {
        let speed = |axis: usize, num: f32| {
            let low = dmin.get(axis).copied().unwrap_or(0.0);
            let high = dmax.get(axis).copied().unwrap_or(0.0);
            low + (high - low) * num
        };
        self.requested(
            rand,
            (time, org, color, effect, count),
            (BOX_JITTER_MASK, BOX_JITTER_CENTRE),
            &speed,
        );
    }

    /// `R_RunParticleEffect3 (org, box, color, effect, count)`, `svc_particle3` (H2-19.3):
    /// each speed `(box * num * 2) - box`, the offset `(rand() & 15) - 8`.
    pub fn run_effect3(
        &mut self,
        rand: &mut dyn Random,
        (time, org): (f32, [f32; 3]),
        size: [f32; 3],
        (color, effect, count): (i32, i32, i32),
    ) {
        let speed = |axis: usize, num: f32| {
            let b = size.get(axis).copied().unwrap_or(0.0);
            (b * num * 2.0) - b
        };
        self.requested(
            rand,
            (time, org, color, effect, count),
            (JITTER_MASK, JITTER_CENTRE),
            &speed,
        );
    }

    /// `R_RunParticleEffect4 (org, radius, color, effect, count)`, `svc_particle4`
    /// (H2-19.3): each speed `(radius * num * 2) - radius`, the offset `(rand() & 15) - 8`.
    pub fn run_effect4(
        &mut self,
        rand: &mut dyn Random,
        (time, org): (f32, [f32; 3]),
        radius: f32,
        (color, effect, count): (i32, i32, i32),
    ) {
        let speed = |_: usize, num: f32| (radius * num * 2.0) - radius;
        self.requested(
            rand,
            (time, org, color, effect, count),
            (JITTER_MASK, JITTER_CENTRE),
            &speed,
        );
    }

    /// `R_ParticleExplosion (org)` (H2-19.4): 1024 explosion particles.
    pub fn explosion(&mut self, rand: &mut dyn Random, time: f32, org: [f32; 3]) {
        for i in 0..EXPLOSION_COUNT {
            let Some(p) = self.alloc() else { return };
            Self::explosion_particle(p, rand, time, i, org);
        }
    }

    /// `R_ColoredParticleExplosion (org, color, radius, counter)`, `svc_particle_explosion`
    /// (H2-19.4): `counter` particles of `color` living 3 seconds, each axis offset `(rand()
    /// % (radius * 2)) - radius`.
    ///
    /// # Errors
    ///
    /// [`Hexen2ParticleError::ZeroRadius`] when a particle is placed with a radius of 0.
    pub fn colored_explosion(
        &mut self,
        rand: &mut dyn Random,
        (time, org): (f32, [f32; 3]),
        color: i32,
        radius: i32,
        counter: i32,
    ) -> Result<(), Hexen2ParticleError> {
        let width = radius.wrapping_mul(2);
        for i in 0..counter.max(0) {
            let Some(p) = self.alloc() else {
                return Ok(());
            };
            p.die = time + COLORED_LIFE;
            p.color = int_to_float(color);
            p.ramp = int_to_float(rand.rand() & RAMP_START_MASK);
            p.kind = if i & 1 != 0 {
                Hexen2ParticleType::ColoredExplode
            } else {
                Hexen2ParticleType::ColoredExplode2
            };
            for ((o, v), base) in p.origin.iter_mut().zip(p.velocity.iter_mut()).zip(org) {
                let r = rand
                    .rand()
                    .checked_rem(width)
                    .ok_or(Hexen2ParticleError::ZeroRadius)?;
                *o = base + int_to_float(r.wrapping_sub(radius));
                *v = int_to_float(masked(rand, SCATTER_SPEED_MASK, SCATTER_SPEED_CENTRE));
            }
        }
        Ok(())
    }

    /// A splash particle (H2-19.5): moving along `dir`, normalised fast, at `50 + (rand() &
    /// 63)`.
    fn splash_velocity(rand: &mut dyn Random, dir: [f32; 3]) -> [f32; 3] {
        let (unit_dir, _) = normalize_fast(dir);
        let speed = int_to_float(SPLASH_SPEED.wrapping_add(rand.rand() & SPLASH_SPEED_MASK));
        unit_dir.map(|d| d * speed)
    }

    /// `R_LavaSplash (org)` (H2-19.5).
    pub fn lava_splash(&mut self, rand: &mut dyn Random, time: f32, org: [f32; 3]) {
        for i in -SPLASH_HALF..SPLASH_HALF {
            for j in -SPLASH_HALF..SPLASH_HALF {
                let Some(p) = self.alloc() else { return };
                let life = f64::from(rand.rand() & LAVA_LIFE_MASK) * SPLASH_LIFE_STEP;
                p.die = later(time, LAVA_LIFE + life);
                p.color = int_to_float(LAVA_COLOR.wrapping_add(rand.rand() & COLOR_SPREAD_MASK));
                p.kind = Hexen2ParticleType::SlowGrav;
                let cell =
                    |n: i32, r: i32| int_to_float(n.wrapping_mul(SPLASH_CELL).wrapping_add(r));
                let dx = cell(j, rand.rand() & COLOR_SPREAD_MASK);
                let dy = cell(i, rand.rand() & COLOR_SPREAD_MASK);
                let [ox, oy, oz] = org;
                p.origin = [
                    ox + dx,
                    oy + dy,
                    oz + int_to_float(rand.rand() & LAVA_HEIGHT_MASK),
                ];
                p.velocity = Self::splash_velocity(rand, [dx, dy, LAVA_UP]);
            }
        }
    }

    /// The teleport splash's and the dark field's particle at cell `(i, j, k)` (H2-19.5):
    /// `org + i + (rand() & 3)` on each axis, added in that order, moving along `(j, i, k) *
    /// 8`.
    fn flash(p: &mut Hexen2Particle, rand: &mut dyn Random, org: [f32; 3], [i, j, k]: [i32; 3]) {
        let [ox, oy, oz] = org;
        let at = |base: f32, n: i32, r: i32| base + int_to_float(n) + int_to_float(r);
        let x = at(ox, i, rand.rand() & FLASH_OFFSET_MASK);
        let y = at(oy, j, rand.rand() & FLASH_OFFSET_MASK);
        let z = at(oz, k, rand.rand() & FLASH_OFFSET_MASK);
        p.origin = [x, y, z];
        let dir = [j, i, k].map(|n| int_to_float(n.wrapping_mul(SPLASH_CELL)));
        p.velocity = Self::splash_velocity(rand, dir);
    }

    /// `R_TeleportSplash (org)` (H2-19.5).
    pub fn teleport_splash(&mut self, rand: &mut dyn Random, time: f32, org: [f32; 3]) {
        for i in (-SPLASH_HALF..SPLASH_HALF).step_by(TELEPORT_STEP) {
            for j in (-SPLASH_HALF..SPLASH_HALF).step_by(TELEPORT_STEP) {
                for k in (TELEPORT_LOW..TELEPORT_HIGH).step_by(TELEPORT_STEP) {
                    let Some(p) = self.alloc() else { return };
                    let life = f64::from(rand.rand() & FLASH_LIFE_MASK) * SPLASH_LIFE_STEP;
                    p.die = later(time, FLASH_LIFE + life);
                    p.color =
                        int_to_float(TELEPORT_COLOR.wrapping_add(rand.rand() & COLOR_SPREAD_MASK));
                    p.kind = Hexen2ParticleType::SlowGrav;
                    Self::flash(p, rand, org, [i, j, k]);
                }
            }
        }
    }

    /// `R_DarkFieldParticles (ent)`, `EF_DARKFIELD` (H2-19.5): the teleport's splash on a
    /// grid of 8 from the entity's origin up, coloured `150 + (rand() % 6)`.
    pub fn dark_field(&mut self, rand: &mut dyn Random, time: f32, org: [f32; 3]) {
        for i in (-SPLASH_HALF..SPLASH_HALF).step_by(FIELD_STEP) {
            for j in (-SPLASH_HALF..SPLASH_HALF).step_by(FIELD_STEP) {
                for k in (0..FIELD_HIGH).step_by(FIELD_STEP) {
                    let Some(p) = self.alloc() else { return };
                    let life = f64::from(rand.rand() & FLASH_LIFE_MASK) * SPLASH_LIFE_STEP;
                    p.die = later(time, FLASH_LIFE + life);
                    p.color = int_to_float(DARK_COLOR.wrapping_add(rem(rand, DARK_COLORS)));
                    p.kind = Hexen2ParticleType::SlowGrav;
                    Self::flash(p, rand, org, [i, j, k]);
                }
            }
        }
    }

    /// `R_RunQuakeEffect (org, distance)` (H2-19.7): 100 particles on a circle of up to
    /// `distance` around `org`, at its height.
    pub fn quake_effect(&mut self, rand: &mut dyn Random, time: f32, org: [f32; 3], distance: f32) {
        for _ in 0..QUAKE_PARTICLES {
            let Some(p) = self.alloc() else { return };
            p.die = later(
                time,
                QUAKE_LIFE_STEP * f64::from(rem(rand, EFFECT_LIFE_STEPS)),
            );
            // The two draws are taken left to right, as GCC orders them.
            let low = rand.rand() & RAMP_START_MASK;
            let row = rem(rand, QUAKE_ROWS).wrapping_mul(PALETTE_ROW);
            p.color = int_to_float(low.wrapping_add(row).wrapping_add(QUAKE_BASE_COLOR));
            p.kind = Hexen2ParticleType::Quake;
            p.ramp = 0.0;
            let reach = distance * unit(rand);
            let num = unit(rand);
            let (sin, cos) = sin_cos(double_to_float(f64::from(num * 2.0) * PI));
            let [ox, oy, oz] = org;
            // "p->org[2] = org[2] + 15*num; p->org[2] = org[2];": the draw is taken and dropped.
            unit(rand);
            p.origin = [cos * reach + ox, sin * reach + oy, oz];
            let across = |n: f32| (n * QUAKE_SPREAD) - QUAKE_SPREAD_CENTRE;
            let vx = across(unit(rand));
            let vy = across(unit(rand));
            let vz = QUAKE_RISE * unit(rand) + QUAKE_RISE_BASE;
            p.velocity = [vx, vy, vz];
        }
    }

    /// `R_SunStaffTrail (source, dest)` (H2-19.7): a spit particle every 10 units of the
    /// fast length, `source` stepping one unit along the way each time; the stream's source
    /// is the one moved.
    pub fn sunstaff_trail(
        &mut self,
        rand: &mut dyn Random,
        time: f32,
        source: &mut [f32; 3],
        dest: [f32; 3],
    ) {
        let [sx, sy, sz] = *source;
        let [dx, dy, dz] = dest;
        let (dist, mut length) = normalize_fast([dx - sx, dy - sy, dz - sz]);
        while length > 0.0 {
            length -= SUNSTAFF_STEP;
            let Some(p) = self.alloc() else { return };
            p.die = time + REQUEST_LIFE;
            p.ramp = int_to_float(rand.rand() & RAMP_START_MASK);
            p.color = p.ramp_color(&H2_RAMP6);
            p.kind = Hexen2ParticleType::Spit;
            for (o, s) in p.origin.iter_mut().zip(*source) {
                *o = s + int_to_float(masked(rand, SMALL_JITTER_MASK, SMALL_JITTER_CENTRE));
            }
            let vx = int_to_float(rem(rand, DRIFT).wrapping_sub(DRIFT_CENTRE));
            let vy = int_to_float(rem(rand, DRIFT).wrapping_sub(DRIFT_CENTRE));
            let vz = int_to_float(rem(rand, DRIFT));
            p.velocity = [vx, vy, vz];
            for (s, d) in source.iter_mut().zip(dist) {
                *s += d;
            }
        }
    }

    /// `RiderParticle` and `GravityWellParticle` (H2-19.7): `rider_origin` set to `origin`,
    /// then `count` particles on a circle 300 to 555 out, colour `color (rand)`.
    fn swirl(
        &mut self,
        rand: &mut dyn Random,
        (time, origin, count): (f32, [f32; 3], i32),
        kind: Hexen2ParticleType,
        color: &dyn Fn(&mut dyn Random) -> i32,
    ) {
        self.rider_origin = origin;
        for _ in 0..count.max(0) {
            let Some(p) = self.alloc() else { return };
            p.die = time + SWIRL_LIFE;
            p.color = int_to_float(color(rand));
            p.kind = kind;
            p.ramp = 0.0;
            let angle = double_to_float(f64::from(rem(rand, DEGREES)) / (2.0 * PI));
            let radius = int_to_float(SWIRL_RADIUS.wrapping_add(rand.rand() & BYTE_MASK));
            let (sin, cos) = sin_cos(angle);
            let [ox, oy, oz] = origin;
            let height = int_to_float(masked(rand, BYTE_MASK, SWIRL_HEIGHT_CENTRE));
            p.origin = [sin * radius + ox, cos * radius + oy, oz + height];
            let vx = int_to_float(masked(rand, BYTE_MASK, SWIRL_SPEED_CENTRE));
            let vy = int_to_float(masked(rand, BYTE_MASK, SWIRL_SPEED_CENTRE));
            let vz = int_to_float(masked(rand, BYTE_MASK, SWIRL_SPEED_CENTRE));
            p.velocity = [vx, vy, vz];
        }
    }

    /// `RiderParticle (count, origin)` (H2-19.7).
    pub fn rider(&mut self, rand: &mut dyn Random, time: f32, count: i32, origin: [f32; 3]) {
        self.swirl(
            rand,
            (time, origin, count),
            Hexen2ParticleType::RiderDeath,
            &|_| RIDER_COLOR,
        );
    }

    /// `GravityWellParticle (count, origin, color)` (H2-19.7).
    pub fn gravity_well(
        &mut self,
        rand: &mut dyn Random,
        (time, origin): (f32, [f32; 3]),
        count: i32,
        color: i32,
    ) {
        self.swirl(
            rand,
            (time, origin, count),
            Hexen2ParticleType::GravityWell,
            &|rand| color.wrapping_add(rand.rand() & WELL_COLOR_MASK),
        );
    }

    /// `R_RocketTrail (start, end, type)` (H2-19.8).
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per trail type, in r_part.c's order, reads best whole"
    )]
    pub fn rocket_trail(
        &mut self,
        rand: &mut dyn Random,
        time: f32,
        (start, end): ([f32; 3], [f32; 3]),
        trail: Hexen2Trail,
    ) {
        let [sx, sy, sz] = start;
        let [ex, ey, ez] = end;
        let (vec, mut len) = normalize_fast([ex - sx, ey - sy, ez - sz]);
        let (size, step) = trail.spacing();
        let dist = vec.map(|v| v * step);
        let lifetime = if trail == Hexen2Trail::AcidBall {
            ACID_LIFE
        } else {
            TRAIL_LIFE
        };
        let mut at = start;
        let mut tracercount = self.tracercount;
        let near = |rand: &mut dyn Random, base: [f32; 3], range: i32, centre: i32| {
            base.map(|b| b + int_to_float(rem(rand, range).wrapping_sub(centre)))
        };
        let masked3 = |rand: &mut dyn Random, base: [f32; 3], mask: i32, centre: i32| {
            base.map(|b| b + int_to_float(masked(rand, mask, centre)))
        };
        while len > 0.0 {
            len -= size;
            let Some(p) = self.alloc() else { break };
            p.die = time + lifetime;
            let [ax, ay, az] = at;
            match trail {
                Hexen2Trail::RocketTrail | Hexen2Trail::Smoke => {
                    let first = if trail == Hexen2Trail::Smoke {
                        SMOKE_RAMP_START
                    } else {
                        0.0
                    };
                    p.ramp = int_to_float(rand.rand() & RAMP_START_MASK) + first;
                    p.color = p.ramp_color(&H2_RAMP3);
                    p.kind = Hexen2ParticleType::Fire;
                    p.origin = near(rand, at, TRAIL_JITTER, TRAIL_JITTER_CENTRE);
                }
                Hexen2Trail::Blood | Hexen2Trail::SlightBlood => {
                    p.kind = Hexen2ParticleType::SlowGrav;
                    p.color =
                        int_to_float(BLOOD_COLOR.wrapping_add(rand.rand() & COLOR_SPREAD_MASK));
                    p.origin = near(rand, at, TRAIL_JITTER, TRAIL_JITTER_CENTRE);
                    if trail == Hexen2Trail::SlightBlood {
                        len -= size;
                    }
                }
                Hexen2Trail::Tracer | Hexen2Trail::Tracer2 => {
                    p.die = time + TRACER_LIFE;
                    p.kind = Hexen2ParticleType::Static;
                    p.color = int_to_float(if trail == Hexen2Trail::Tracer {
                        TRACER_COLOR.wrapping_add(rand.rand() & TRACER_MASK)
                    } else {
                        TRACER2_COLOR.wrapping_add((tracercount & TRACER_BRIGHT) << 1)
                    });
                    tracercount = tracercount.wrapping_add(1);
                    p.origin = at;
                    let [vx, vy, _] = vec;
                    p.velocity = if tracercount & 1 != 0 {
                        [TRACER_SPEED * vy, TRACER_SPEED * -vx, 0.0]
                    } else {
                        [TRACER_SPEED * -vy, TRACER_SPEED * vx, 0.0]
                    };
                }
                Hexen2Trail::Bloodshot => {
                    p.kind = Hexen2ParticleType::Darken;
                    p.color =
                        int_to_float(BLOODSHOT_COLOR.wrapping_add(rand.rand() & BLOODSHOT_MASK));
                    p.origin = masked3(rand, at, SMALL_JITTER_MASK, SMALL_JITTER_CENTRE);
                    len -= size;
                }
                Hexen2Trail::VoorTrail => {
                    p.color = int_to_float(VOOR_COLOR.wrapping_add(rand.rand() & RAMP_START_MASK));
                    p.kind = Hexen2ParticleType::Static;
                    p.die = time + VOOR_LIFE;
                    p.origin = masked3(rand, at, JITTER_MASK, JITTER_CENTRE);
                }
                Hexen2Trail::Fireball
                | Hexen2Trail::AcidBall
                | Hexen2Trail::Ice
                | Hexen2Trail::Spit => {
                    p.ramp = int_to_float(rand.rand() & RAMP_START_MASK);
                    let (table, kind): (&[i32], Hexen2ParticleType) = match trail {
                        Hexen2Trail::Fireball => (&H2_RAMP4, Hexen2ParticleType::Fireball),
                        Hexen2Trail::AcidBall => (&H2_RAMP10, Hexen2ParticleType::AcidBall),
                        Hexen2Trail::Ice => (&H2_RAMP5, Hexen2ParticleType::Ice),
                        _ => (&H2_RAMP6, Hexen2ParticleType::Spit),
                    };
                    p.color = p.ramp_color(table);
                    p.kind = kind;
                    if trail == Hexen2Trail::AcidBall {
                        p.die = time + ACID_PARTICLE_LIFE;
                    }
                    let [x, y, z] = masked3(rand, at, SMALL_JITTER_MASK, SMALL_JITTER_CENTRE);
                    p.origin = [x, y, z + MODEL_LIFT];
                    let drift = |rand: &mut dyn Random, range: i32, centre: i32| {
                        int_to_float(rem(rand, range).wrapping_sub(centre))
                    };
                    p.velocity = match trail {
                        Hexen2Trail::Fireball => {
                            let x = drift(rand, FIREBALL_SPEED, FIREBALL_SPEED_CENTRE);
                            let y = drift(rand, FIREBALL_SPEED, FIREBALL_SPEED_CENTRE);
                            [x, y, drift(rand, FIREBALL_SPEED, FIREBALL_SPEED_CENTRE)]
                        }
                        Hexen2Trail::AcidBall => {
                            let x = drift(rand, ACID_SPEED, ACID_SPEED_CENTRE);
                            let y = drift(rand, ACID_SPEED, ACID_SPEED_CENTRE);
                            [x, y, drift(rand, ACID_SPEED, ACID_SPEED_CENTRE)]
                        }
                        Hexen2Trail::Ice => {
                            let x = drift(rand, ICE_SPEED, ICE_SPEED_CENTRE);
                            let y = drift(rand, ICE_SPEED, ICE_SPEED_CENTRE);
                            [x, y, drift(rand, ICE_FALL, ICE_FALL_CENTRE)]
                        }
                        _ => {
                            let x = drift(rand, DRIFT, DRIFT_CENTRE);
                            let y = drift(rand, DRIFT, DRIFT_CENTRE);
                            [x, y, drift(rand, DRIFT, 0)]
                        }
                    };
                }
                Hexen2Trail::Spell => {
                    p.ramp = int_to_float(rand.rand() & RAMP_START_MASK);
                    p.color = p.ramp_color(&H2_RAMP6);
                    p.kind = Hexen2ParticleType::Spell;
                    p.origin = masked3(rand, at, SMALL_JITTER_MASK, SMALL_JITTER_CENTRE);
                    // The drift is drawn and then replaced by the speed back along the trail.
                    for _ in ZERO_VECTOR {
                        rem(rand, DRIFT);
                    }
                    p.velocity = vec.map(|v| v * SPELL_SPEED);
                }
                Hexen2Trail::Vorpal => {
                    p.kind = Hexen2ParticleType::Vorpal;
                    p.color =
                        int_to_float(VORPAL_COLOR.wrapping_add(rand.rand() & RAMP_START_MASK));
                    let x =
                        ax + int_to_float(rem(rand, WIDE_JITTER).wrapping_sub(WIDE_JITTER_CENTRE));
                    let y =
                        ay + int_to_float(rem(rand, WIDE_JITTER).wrapping_sub(WIDE_JITTER_CENTRE));
                    let z = az + int_to_float(masked(rand, JITTER_MASK, JITTER_CENTRE));
                    p.origin = [x, y, z];
                }
                Hexen2Trail::SetStaff => {
                    p.kind = Hexen2ParticleType::SetStaff;
                    p.color = int_to_float(H2_RAMP9[0]);
                    p.ramp = int_to_float(rand.rand() & RAMP_START_MASK);
                    let x = ax
                        + int_to_float(rem(rand, TRAIL_JITTER).wrapping_sub(TRAIL_JITTER_CENTRE));
                    let y = ay
                        + int_to_float(rem(rand, TRAIL_JITTER).wrapping_sub(TRAIL_JITTER_CENTRE));
                    let z = az + int_to_float(rem(rand, DRIFT).wrapping_sub(DRIFT_CENTRE));
                    p.origin = [x, y, z];
                    let vx = int_to_float(masked(rand, SETSTAFF_SPEED_MASK, SETSTAFF_SPEED_CENTRE));
                    let vy = int_to_float(masked(rand, SETSTAFF_SPEED_MASK, SETSTAFF_SPEED_CENTRE));
                    p.velocity = [vx, vy, 0.0];
                }
                Hexen2Trail::MagicMissile | Hexen2Trail::BoneShard => {
                    if trail == Hexen2Trail::MagicMissile {
                        p.kind = Hexen2ParticleType::MagicMissile;
                        p.color = int_to_float(
                            MISSILE_COLOR.wrapping_add(rand.rand() & MISSILE_COLOR_MASK),
                        );
                        p.ramp = int_to_float(rand.rand() & RAMP_START_MASK);
                    } else {
                        p.kind = Hexen2ParticleType::BoneShard;
                        p.color =
                            int_to_float(BONE_COLOR.wrapping_add(rand.rand() & BONE_COLOR_MASK));
                    }
                    let wide = |rand: &mut dyn Random| {
                        int_to_float(rem(rand, WIDE_JITTER).wrapping_sub(WIDE_JITTER_CENTRE))
                    };
                    let x = ax + wide(rand);
                    let y = ay + wide(rand);
                    let z = az + wide(rand);
                    p.origin = [x, y, z];
                    let fall = (rand.rand() & JITTER_MASK).wrapping_add(MISSILE_FALL_BASE);
                    p.velocity = [0.0, 0.0, int_to_float(fall.wrapping_neg())];
                }
                Hexen2Trail::Scarab => {
                    p.kind = Hexen2ParticleType::Scarab;
                    p.color =
                        int_to_float(SCARAB_COLOR.wrapping_add(rand.rand() & RAMP_START_MASK));
                    p.origin = masked3(rand, at, SCARAB_MASK, 0);
                    let fall = rand.rand() & SCARAB_MASK;
                    p.velocity = [0.0, 0.0, int_to_float(fall.wrapping_neg())];
                }
            }
            for (a, d) in at.iter_mut().zip(dist) {
                *a += d;
            }
        }
        self.tracercount = tracercount;
    }

    /// `R_RainEffect (org, e_size, x_dir, y_dir, color, count)`, `svc_raineffect` (H2-19.6):
    /// each drop falls `rand() % 956`, at least 256, for as long as the box is tall, from a
    /// point of the box's top.
    ///
    /// # Errors
    ///
    /// [`Hexen2ParticleError::EmptyBox`] when a drop is placed in a box under a unit across.
    pub fn rain(
        &mut self,
        rand: &mut dyn Random,
        (time, org, size): (f32, [f32; 3], [f32; 3]),
        (x_dir, y_dir): (i32, i32),
        color: i32,
        count: i32,
    ) -> Result<(), Hexen2ParticleError> {
        let [ox, oy, oz] = org;
        let [wide, deep, tall] = size;
        for _ in 0..count.max(0) {
            let Some(p) = self.alloc() else {
                return Ok(());
            };
            let mut fall = int_to_float(rem(rand, RAIN_FALL).wrapping_neg());
            if fall > -RAIN_MIN_FALL {
                fall += -RAIN_MIN_FALL;
            }
            p.velocity = [int_to_float(x_dir), int_to_float(y_dir), fall];
            p.die = time + -(tall / fall);
            p.color = int_to_float(color);
            p.ramp = int_to_float(rand.rand() & RAMP_START_MASK);
            p.kind = Hexen2ParticleType::Rain;
            let across = |rand: &mut dyn Random, width: f32| {
                rand.rand()
                    .checked_rem(float_to_int(width))
                    .map(int_to_float)
                    .ok_or(Hexen2ParticleError::EmptyBox)
            };
            let x = ox + across(rand, wide)?;
            let y = oy + across(rand, deep)?;
            p.origin = [x, y, oz];
        }
        Ok(())
    }

    /// `R_SnowEffect (org1, org2, flags, alldir, count)` (H2-19.6): `count` flakes from a
    /// point of the box's top whose leaf is empty, at most 50 tries more.
    ///
    /// # Errors
    ///
    /// [`Hexen2ParticleError::EmptyBox`] for a box under a unit across, and
    /// [`Hexen2ParticleError::SnowTop`] when a flake finds no empty leaf.
    pub fn snow(
        &mut self,
        rand: &mut dyn Random,
        (time, org1, org2): (f32, [f32; 3], [f32; 3]),
        (flags, alldir): (SnowFlags, [f32; 3]),
        count: i32,
        contents: LeafContents<'_>,
    ) -> Result<(), Hexen2ParticleError> {
        let [x1, y1, _] = org1;
        let [x2, y2, top] = org2;
        let place = |rand: &mut dyn Random| -> Result<(f32, f32), Hexen2ParticleError> {
            let across = |rand: &mut dyn Random, low: f32, high: f32| {
                rand.rand()
                    .checked_rem(float_to_int(high - low))
                    .map(|r| low + int_to_float(r))
                    .ok_or(Hexen2ParticleError::EmptyBox)
            };
            let x = across(rand, x1, x2)?;
            Ok((x, across(rand, y1, y2)?))
        };
        for _ in 0..count.wrapping_mul(SNOW_ACTIVE).max(0) {
            let Some(p) = self.alloc() else {
                return Ok(());
            };
            let [dx, dy, dz] = alldir;
            let fall = (rand.rand() & SNOW_FALL_MASK).wrapping_add(SNOW_FALL_BASE);
            p.velocity = [dx, dy, dz * int_to_float(fall) / SNOW_FALL_SCALE];
            p.flags = flags;
            p.count = if (rand.rand() & HAPPY_MASK) <= HAPPY_ODDS {
                H2_HAPPY_SNOW
            } else if flags.has(SnowFlags::FLUFFY)
                || (flags.has(SnowFlags::MIXED) && rand.rand() & MIXED_MASK != 0)
            {
                u8::try_from((rand.rand() & FLUFFY_MASK).wrapping_add(FLUFFY_BASE))
                    .unwrap_or(H2_FLAKE)
            } else {
                H2_FLAKE
            };
            let mut color = if flags.has(SnowFlags::HALF_BRIGHT) {
                DARK_FLAKE.wrapping_add(rem(rand, DARK_FLAKES))
            } else {
                BRIGHT_FLAKE.wrapping_add(rem(rand, BRIGHT_FLAKES))
            };
            if !flags.has(SnowFlags::NO_TRANS) {
                color = color.wrapping_add(H2_TRANSLUCENT);
            }
            p.color = int_to_float(color);
            p.die = time + SNOW_LIFE;
            p.ramp = int_to_float(rand.rand() & RAMP_START_MASK);
            p.kind = Hexen2ParticleType::Snow;
            let (x, y) = place(rand)?;
            p.origin = [x, y, top];
            let mut tries = SNOW_TRIES;
            while contents(p.origin) != H2_CONTENTS_EMPTY && tries != 0 {
                let (x, y) = place(rand)?;
                p.origin = [x, y, top];
                tries = tries.wrapping_sub(1);
            }
            if contents(p.origin) != H2_CONTENTS_EMPTY {
                return Err(Hexen2ParticleError::SnowTop);
            }
            p.min_org = org1;
            p.max_org = org2;
        }
        Ok(())
    }

    /// `R_UpdateParticles` (H2-19.9, H2-19.10): the dead freed, then each particle, newest
    /// first, moved for `frametime` (`cl.time - cl.oldtime`) and stepped by its type, with
    /// `gravity` the server's `sv_gravity`.
    pub fn update(
        &mut self,
        rand: &mut dyn Random,
        (time, frametime, gravity): (f32, f32, f32),
        contents: LeafContents<'_>,
    ) {
        self.active.retain(|p| p.die >= time);
        let fg = f64::from(frametime * gravity);
        let frame = Frame {
            frametime,
            time1: frametime * RATE1,
            time2: frametime * RATE2,
            time3: frametime * RATE3,
            time4: frametime * RATE4,
            grav: double_to_float(fg * GRAVITY_SCALE),
            grav2: double_to_float(fg * GRAVITY2_SCALE),
            dvel: GROWTH * frametime,
            percent: double_to_float(f64::from(frametime) / HX_FRAME_TIME),
            rider_origin: self.rider_origin,
        };
        for p in self.active.iter_mut().rev() {
            match p.kind {
                Hexen2ParticleType::Rain => {
                    let step = p
                        .velocity
                        .map(|v| double_to_float(f64::from(v) * RAIN_STEP));
                    for _ in 0..RAIN_STEPS {
                        for (o, s) in p.origin.iter_mut().zip(step) {
                            *o += s;
                        }
                    }
                    let rest = f64::from(frametime) - RAIN_REST;
                    for (o, v) in p.origin.iter_mut().zip(p.velocity) {
                        *o = double_to_float(f64::from(*o) + f64::from(v) * rest);
                    }
                }
                Hexen2ParticleType::Snow => p.fall(rand, frametime, contents),
                _ => {
                    for (o, v) in p.origin.iter_mut().zip(p.velocity) {
                        *o += v * frametime;
                    }
                }
            }
            p.step(&frame);
        }
    }
}

#[cfg(test)]
mod tests;
