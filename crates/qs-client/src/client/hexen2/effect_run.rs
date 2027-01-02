// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_effect.c, CL_ParseEffect, CL_FreeEffect, CL_EndEffect, CL_LinkEntity, CL_UpdateEffects, NewEffectEntity, FreeEffectEntity
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/effects.h, EffectT

//! Hexen II's client effects as they run (H2-21): the entities an effect draws, from the
//! models the client loads by name, and each type's frame by frame work, its particles, its
//! animation and its end.

use crate::scene::{DrawLooks, EntitySlot, Paint, PoseBlend, SceneEntity};
use qc_builtins::hexen2_effects::EffectParams;
use qc_vm::convert::{double_to_float, double_to_int, float_to_int, int_to_float};
use qs_sim::angle_vectors;
use qs_units::{Axis, Vec3};

use super::Hexen2;
use crate::client::fteqw::MovedModel;
use crate::client::{Client, GameState, ModelIndex, ParseError};
use crate::entity::Entity;
use crate::models::{ModelKind, Models, Random};
use crate::particles::hexen2::{Hexen2Trail, SnowFlags, normalize_fast, sin_cos};
use crate::view::AXES;

#[cfg(test)]
mod tests;

/// `MAX_EFFECT_ENTITIES` (H2-21.2).
pub(super) const H2_MAX_EFFECT_ENTITIES: usize = 256;

/// Every model `cl_effect.c` and `cl_tent.c` load with `Mod_ForName`, which the client adds to
/// its model list after the server's (H2-21.1).
pub(super) const H2_CLIENT_MODELS: [&str; 102] = [
    "models/stchain.mdl",
    "models/stsunsf1.mdl",
    "models/stsunsf2.mdl",
    "models/stsunsf3.mdl",
    "models/stsunsf4.mdl",
    "models/stsunsf5.mdl",
    "models/stlghtng.mdl",
    "models/stltng2.mdl",
    "models/fambeam.mdl",
    "models/stclrbm.mdl",
    "models/stice.mdl",
    "models/stmedgaz.mdl",
    "models/whtsmk1.spr",
    "models/grnsmk1.spr",
    "models/grysmk1.spr",
    "models/redsmk1.spr",
    "models/telesmk1.spr",
    "models/telesmk2.spr",
    "models/rcloud.spr",
    "models/flamestr.spr",
    "models/muzzle1.spr",
    "models/firewal1.spr",
    "models/firewal2.spr",
    "models/firewal3.spr",
    "models/ghost.spr",
    "models/bspark.spr",
    "models/spark.spr",
    "models/fcircle.spr",
    "models/xplod29.spr",
    "models/sm_white.spr",
    "models/yr_flsh.spr",
    "models/sm_expld.spr",
    "models/bg_expld.spr",
    "models/fl_expld.spr",
    "models/biggy.spr",
    "models/xpspblue.spr",
    "models/rspark.spr",
    "models/gspark.spr",
    "models/icehit.spr",
    "models/medhit.spr",
    "models/mezzoref.spr",
    "models/flrexpl2.spr",
    "models/xbowexpl.spr",
    "models/gen_expl.spr",
    "models/mm_expld.spr",
    "models/bonexpld.spr",
    "models/xplsn_1.spr",
    "models/axplsn_2.spr",
    "models/axplsn_1.spr",
    "models/axplsn_5.spr",
    "models/fboom.spr",
    "models/pow.spr",
    "models/Bluexp3.spr",
    "models/firewal5.spr",
    "models/firewal4.spr",
    "models/vorpshok.mdl",
    "models/gryspt.spr",
    "models/bluflash.spr",
    "models/sm_blue.spr",
    "models/redspt.spr",
    "models/teleport.mdl",
    "models/boneshot.mdl",
    "models/boneshrd.mdl",
    "models/shard1.mdl",
    "models/shard2.mdl",
    "models/shard3.mdl",
    "models/shard4.mdl",
    "models/shard5.mdl",
    "models/splnter1.mdl",
    "models/splnter2.mdl",
    "models/splnter3.mdl",
    "models/splnter4.mdl",
    "models/metlchk1.mdl",
    "models/metlchk2.mdl",
    "models/metlchk3.mdl",
    "models/metlchk4.mdl",
    "models/flesh1.mdl",
    "models/flesh2.mdl",
    "models/flesh3.mdl",
    "models/schunk1.mdl",
    "models/schunk2.mdl",
    "models/schunk3.mdl",
    "models/schunk4.mdl",
    "models/clshard1.mdl",
    "models/clshard2.mdl",
    "models/clshard3.mdl",
    "models/clshard4.mdl",
    "models/leafchk1.mdl",
    "models/leafchk2.mdl",
    "models/leafchk3.mdl",
    "models/hay1.mdl",
    "models/hay2.mdl",
    "models/hay3.mdl",
    "models/clthchk1.mdl",
    "models/clthchk2.mdl",
    "models/clthchk3.mdl",
    "models/shard.mdl",
    "models/tempmetr.mdl",
    "models/sucwp2p.mdl",
    "models/sflesh1.mdl",
    "models/sflesh2.mdl",
    "models/sflesh3.mdl",
];

/// The `CE_*` types `CL_ParseEffect` and `CL_UpdateEffects` tell apart, `effects.h`.
const CE_WHITE_SMOKE: u8 = 4;
const CE_BLUESPARK: u8 = 5;
const CE_YELLOWSPARK: u8 = 6;
const CE_SM_CIRCLE_EXP: u8 = 7;
const CE_BG_CIRCLE_EXP: u8 = 8;
const CE_SM_WHITE_FLASH: u8 = 9;
const CE_WHITE_FLASH: u8 = 10;
const CE_YELLOWRED_FLASH: u8 = 11;
const CE_BLUE_FLASH: u8 = 12;
const CE_SM_BLUE_FLASH: u8 = 13;
const CE_RED_FLASH: u8 = 14;
const CE_SM_EXPLOSION: u8 = 15;
const CE_LG_EXPLOSION: u8 = 16;
const CE_FLOOR_EXPLOSION: u8 = 17;
const CE_RIDER_DEATH: u8 = 18;
const CE_BLUE_EXPLOSION: u8 = 19;
const CE_GREEN_SMOKE: u8 = 20;
const CE_GREY_SMOKE: u8 = 21;
const CE_RED_SMOKE: u8 = 22;
const CE_SLOW_WHITE_SMOKE: u8 = 23;
const CE_REDSPARK: u8 = 24;
const CE_GREENSPARK: u8 = 25;
const CE_TELESMK1: u8 = 26;
const CE_TELESMK2: u8 = 27;
const CE_ICEHIT: u8 = 28;
const CE_MEDUSA_HIT: u8 = 29;
const CE_MEZZO_REFLECT: u8 = 30;
const CE_FLOOR_EXPLOSION2: u8 = 31;
const CE_XBOW_EXPLOSION: u8 = 32;
const CE_NEW_EXPLOSION: u8 = 33;
const CE_MAGIC_MISSILE_EXPLOSION: u8 = 34;
const CE_GHOST: u8 = 35;
const CE_BONE_EXPLOSION: u8 = 36;
const CE_REDCLOUD: u8 = 37;
const CE_TELEPORTERPUFFS: u8 = 38;
const CE_BONESHRAPNEL: u8 = 41;
const CE_FLAMESTREAM: u8 = 42;
const CE_BLDRN_EXPL: u8 = 45;
const CE_ACID_MUZZFL: u8 = 46;
const CE_ACID_HIT: u8 = 47;
const CE_FIREWALL_SMALL: u8 = 48;
const CE_FIREWALL_MEDIUM: u8 = 49;
const CE_FIREWALL_LARGE: u8 = 50;
const CE_LBALL_EXPL: u8 = 51;
const CE_ACID_SPLAT: u8 = 52;
const CE_ACID_EXPL: u8 = 53;
const CE_FBOOM: u8 = 54;
const CE_BOMB: u8 = 56;
const CE_BRN_BOUNCE: u8 = 57;
const CE_LSHOCK: u8 = 58;
const CE_FLAMEWALL: u8 = 59;
const CE_FLAMEWALL2: u8 = 60;
const CE_FLOOR_EXPLOSION3: u8 = 61;
const CE_ONFIRE: u8 = 62;

/// The draw flags the effects' entities take, `quakedef.h` (H2-21.3).
const DRF_TRANSLUCENT: i32 = 128;
const MLS_ABSLIGHT: i32 = 7;
const MLS_TORCH: i32 = 3;
const SCALE_TYPE_XYONLY: i32 = 8;

/// `HX_FRAME_TIME`, a `double`: the step of an effect's animation (H2-21.5).
const HX_FRAME_TIME: f64 = 0.05;
/// `CE_BG_CIRCLE_EXP`'s step, "`HX_FRAME_TIME * 2`".
const SLOW_FRAME_TIME: f64 = HX_FRAME_TIME * 2.0;
/// `HX_FRAME_TIME` as the `float` smoke time takes it when its frame length is 0.
const SMOKE_FRAME_TIME: f32 = 0.05;
/// The teleporter's "`framelength = .05`".
const TELEPORTER_FRAME_TIME: f32 = 0.05;

/// The snow's "`next_time >= 0.10`" and "`distance < 1024`" (H2-21.4).
const SNOW_WAIT: f32 = 0.10;
const SNOW_RANGE: f32 = 1024.0;
/// "`snow_org[0] *= 0.5;`": the middle of the snow's box.
const SNOW_MIDDLE: f32 = 0.5;
/// The fountain's box, by `vright`, `vforward` and `vup` (H2-21.4): its low corner `-3, -3,
/// 2`, its high `3, 3, 10`, each times 15.
const FOUNTAIN_LOW: [f32; 3] = [-3.0, -3.0, 2.0];
const FOUNTAIN_HIGH: [f32; 3] = [3.0, 3.0, 10.0];
const FOUNTAIN_SCALE: f32 = 15.0;
/// `pt_fastgrav`, the fountain's particle type.
const PT_FASTGRAV: i32 = 2;

/// The acid muzzle flash's, the ghost's and the fire's absolute light (H2-21.3).
const ACID_MUZZLE_LIGHT: i32 = 51;
const GHOST_LIGHT: i32 = 127;
const FULL_LIGHT: i32 = 255;
/// The fire's three walls: "`float rdm = rand() & 3;`".
const FIRE_WALLS_MASK: i32 = 3;
/// The vorpal shock's roll and scale.
const SHOCK_ROLL: f32 = 90.0;
const SHOCK_SCALE: i32 = 255;
/// It shrinks by 10 a frame and goes at 10 (H2-21.5).
const SHOCK_SHRINK: i32 = 10;
const SHOCK_GONE: i32 = 10;

/// The teleporter's puffs: eight, 45 degrees apart, at 10 units a frame.
const PUFFS: usize = 8;
const PUFF_TURN: i32 = 45;
const PUFF_SPEED: f32 = 10.0;
/// Its body: scale 100, losing 15 a step, gone at 10, turning 45 degrees a frame.
const BODY_SCALE: i32 = 100;
const BODY_SHRINK: i32 = 15;
const BODY_GONE: i32 = 10;
const BODY_TURN: f32 = 45.0;

/// The rider's death: a stage a second, its circle of 30 around the origin, the flash at
/// stage 7 and the end after 13 (H2-21.4).
const RIDER_STAGE_TIME: f32 = 1.0;
const RIDER_RADIUS: f32 = 30.0;
const RIDER_LAST_COUNT: i32 = 6;
const RIDER_FLASH_STAGE: i32 = 7;
const RIDER_LAST_STAGE: i32 = 13;
/// The gravity well turns twice as fast, "`rand() % 8`" particles a frame.
const WELL_SPEED: f32 = 2.0;
const WELL_COUNTS: i32 = 8;

/// The chunks: at most 16, lasting 4 seconds, scaled from `30 + 100 * (count / 40.0)` plus up
/// to 39, falling at 500, shrinking by `.7` in their last three frames (H2-21.3, H2-21.5).
const MAX_CHUNKS: usize = 16;
const CHUNK_TIME: f32 = 4.0;
const CHUNK_SCALE_BASE: f64 = 30.0;
const CHUNK_SCALE_PER: f64 = 100.0;
const CHUNK_SCALE_COUNT: f64 = 40.0;
const CHUNK_SCALE_SPREAD: i32 = 40;
const CHUNK_SPEED_BASE: f64 = 0.80;
const CHUNK_SPEED_STEPS: i32 = 4;
const CHUNK_SPEED_STEP: f64 = 10.0;
const CHUNK_SPREAD: i32 = 140;
const CHUNK_SPREAD_HALF: i32 = 70;
const CHUNK_TURNS: i32 = 360;
/// The degrees of a turn, `q_sincosdeg`'s `/ 360`.
const DEGREES_IN_TURN: i32 = 360;
const CHUNK_CHOICES: i32 = 100;
const CHUNK_CHOICE_STEP: f64 = 0.01;
const CHUNK_SPINS: usize = 3;
const CHUNK_SPIN: i32 = 850;
const CHUNK_SPIN_HALF: i32 = 425;
const CHUNK_GRAVITY: f32 = 500.0;
const CHUNK_LAST_FRAMES: f32 = 3.0;
const CHUNK_SHRINK: f64 = 0.7;
const ICE_FRAMES: i32 = 2;
/// `CONTENTS_EMPTY`.
const CONTENTS_EMPTY: i32 = -1;

/// The `THINGTYPE_*` of a chunk, `effects.h`.
const THINGTYPE_WOOD: u8 = 2;
const THINGTYPE_METAL: u8 = 3;
const THINGTYPE_FLESH: u8 = 4;
const THINGTYPE_CLAY: u8 = 6;
const THINGTYPE_LEAVES: u8 = 7;
const THINGTYPE_HAY: u8 = 8;
const THINGTYPE_BROWNSTONE: u8 = 9;
const THINGTYPE_CLOTH: u8 = 10;
const THINGTYPE_WOOD_LEAF: u8 = 11;
const THINGTYPE_WOOD_METAL: u8 = 12;
const THINGTYPE_WOOD_STONE: u8 = 13;
const THINGTYPE_METAL_STONE: u8 = 14;
const THINGTYPE_METAL_CLOTH: u8 = 15;
const THINGTYPE_WEBS: u8 = 16;
const THINGTYPE_GLASS: u8 = 17;
const THINGTYPE_ICE: u8 = 18;
const THINGTYPE_CLEARGLASS: u8 = 19;
const THINGTYPE_REDGLASS: u8 = 20;
const THINGTYPE_ACID: u8 = 21;
const THINGTYPE_METEOR: u8 = 22;
const THINGTYPE_GREENFLESH: u8 = 23;
const THINGTYPE_BONE: u8 = 24;

/// The skins a chunk of glass, red glass, webs, brown stone or bone takes.
const CLEAR_GLASS_SKIN: i32 = 1;
const RED_GLASS_SKIN: i32 = 2;
const WEB_SKIN: i32 = 3;
const SECOND_SKIN: i32 = 1;

/// A slot of the effect entities, `EffectEntities[i]` (H2-21.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffectEntityId(usize);

impl EffectEntityId {
    /// The slot's index.
    #[must_use]
    pub const fn index(self) -> usize {
        self.0
    }
}

/// A slot of `cl.Effects`, which the server names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct EffectSlot(usize);

impl EffectSlot {
    /// Slot `index`.
    pub(super) const fn new(index: usize) -> Self {
        Self(index)
    }
}

/// Whether the visible list has room for another entity, `cl_numvisedicts < MAX_VISEDICTS`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Room {
    Free,
    Full,
}

/// An entity an effect draws (H2-21.2): `entity_t`'s fields the effects set.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EffectEntity {
    /// Its model, in the client's model list.
    pub model: ModelIndex,
    /// Its model's `numframes`.
    pub numframes: i32,
    pub origin: Vec3,
    pub angles: [f32; AXES],
    pub frame: i32,
    pub skin: i32,
    /// `scale`, `drawflags` and `abslight`, each an `int`.
    pub scale: i32,
    pub drawflags: i32,
    pub abslight: i32,
}

/// Which way a flash runs through its frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlashWay {
    /// Forward, the first run.
    #[default]
    Forward,
    /// Back, once the last frame is reached: `reverse`.
    Back,
}

/// The chunks of a `CE_CHUNK`, which `CL_ParseEffect` makes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Chunks {
    /// `type`, a `THINGTYPE_*`.
    pub kind: u8,
    /// `numChunks`, at most 16.
    pub count: usize,
    /// Each chunk's entity and velocity.
    pub entities: [EffectEntityId; MAX_CHUNKS],
    pub velocity: [Vec3; MAX_CHUNKS],
    /// `avel`: three spins, chunk `i` taking `i % 3`.
    pub avel: [[f32; AXES]; CHUNK_SPINS],
    /// `time_amount`, the time left.
    pub time_amount: f32,
}

impl Chunks {
    /// The chunks' entities.
    fn held(&self) -> Vec<EffectEntityId> {
        self.entities.iter().take(self.count).copied().collect()
    }
}

/// What an effect keeps while it runs, `EffectT`'s fields beyond what was read (H2-21).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "EffectT's union is as large as its largest member, the chunks'; the slots are fixed"
)]
pub enum EffectRun {
    /// Nothing: a free slot, or an effect `CL_UpdateEffects` does not run.
    #[default]
    Idle,
    /// The rain and the snow: `next_time`.
    Fall { next_time: f32 },
    /// The fountain: `AngleVectors` of its angle.
    Fountain {
        forward: Vec3,
        right: Vec3,
        up: Vec3,
    },
    /// The quake.
    Quake,
    /// A smoke, which moves and animates at its frame length.
    Smoke {
        entity: EffectEntityId,
        time_amount: f32,
    },
    /// An explosion, spark or flash run once through its frames.
    Burst {
        entity: EffectEntityId,
        time_amount: f32,
    },
    /// The vorpal shock, which flickers and shrinks.
    Shock { entity: EffectEntityId },
    /// A flash run forward then back.
    Flash {
        entity: EffectEntityId,
        time_amount: f32,
        way: FlashWay,
    },
    /// The rider's death.
    Rider { time_amount: f32, stage: i32 },
    /// The gravity well.
    Well { time_amount: f32 },
    /// The teleporter's eight puffs.
    Puffs {
        entities: [EffectEntityId; PUFFS],
        velocity: [Vec3; PUFFS],
        time_amount: f32,
    },
    /// The teleporter's body.
    Body {
        entity: EffectEntityId,
        time_amount: f32,
    },
    /// A bone shard.
    Missile {
        entity: EffectEntityId,
        time_amount: f32,
    },
    /// The chunks.
    Chunk(Chunks),
}

impl EffectRun {
    /// Each entity the effect holds, which `CL_FreeEffect` frees.
    fn entities(&self) -> Vec<EffectEntityId> {
        match *self {
            Self::Smoke { entity, .. }
            | Self::Burst { entity, .. }
            | Self::Shock { entity }
            | Self::Flash { entity, .. }
            | Self::Body { entity, .. }
            | Self::Missile { entity, .. } => vec![entity],
            Self::Puffs { entities, .. } => entities.to_vec(),
            Self::Chunk(chunks) => chunks.held(),
            Self::Idle
            | Self::Fall { .. }
            | Self::Fountain { .. }
            | Self::Quake
            | Self::Rider { .. }
            | Self::Well { .. } => Vec::new(),
        }
    }
}

/// The sprite a smoke type draws, its draw flags and absolute light (H2-21.3); `CE_ONFIRE`
/// picks its wall by a draw.
fn smoke_model(kind: u8) -> Option<&'static str> {
    Some(match kind {
        CE_WHITE_SMOKE | CE_SLOW_WHITE_SMOKE => "models/whtsmk1.spr",
        CE_GREEN_SMOKE => "models/grnsmk1.spr",
        CE_GREY_SMOKE => "models/grysmk1.spr",
        CE_RED_SMOKE => "models/redsmk1.spr",
        CE_TELESMK1 => "models/telesmk1.spr",
        CE_TELESMK2 => "models/telesmk2.spr",
        CE_REDCLOUD => "models/rcloud.spr",
        CE_FLAMESTREAM => "models/flamestr.spr",
        CE_ACID_MUZZFL => "models/muzzle1.spr",
        CE_FLAMEWALL => "models/firewal1.spr",
        CE_FLAMEWALL2 => "models/firewal2.spr",
        CE_GHOST => "models/ghost.spr",
        _ => return None,
    })
}

/// The sprite or model an explosion, spark or flash draws (H2-21.3).
fn burst_model(kind: u8) -> Option<&'static str> {
    Some(match kind {
        CE_BLUESPARK => "models/bspark.spr",
        CE_YELLOWSPARK | CE_BRN_BOUNCE => "models/spark.spr",
        CE_SM_CIRCLE_EXP => "models/fcircle.spr",
        CE_BG_CIRCLE_EXP => "models/xplod29.spr",
        CE_SM_WHITE_FLASH => "models/sm_white.spr",
        CE_YELLOWRED_FLASH => "models/yr_flsh.spr",
        CE_SM_EXPLOSION => "models/sm_expld.spr",
        CE_LG_EXPLOSION => "models/bg_expld.spr",
        CE_FLOOR_EXPLOSION => "models/fl_expld.spr",
        CE_FLOOR_EXPLOSION3 => "models/biggy.spr",
        CE_BLUE_EXPLOSION => "models/xpspblue.spr",
        CE_REDSPARK => "models/rspark.spr",
        CE_GREENSPARK => "models/gspark.spr",
        CE_ICEHIT => "models/icehit.spr",
        CE_MEDUSA_HIT => "models/medhit.spr",
        CE_MEZZO_REFLECT => "models/mezzoref.spr",
        CE_FLOOR_EXPLOSION2 => "models/flrexpl2.spr",
        CE_XBOW_EXPLOSION => "models/xbowexpl.spr",
        CE_NEW_EXPLOSION => "models/gen_expl.spr",
        CE_MAGIC_MISSILE_EXPLOSION => "models/mm_expld.spr",
        CE_BONE_EXPLOSION => "models/bonexpld.spr",
        CE_BLDRN_EXPL => "models/xplsn_1.spr",
        CE_ACID_HIT => "models/axplsn_2.spr",
        CE_ACID_SPLAT => "models/axplsn_1.spr",
        CE_ACID_EXPL => "models/axplsn_5.spr",
        CE_FBOOM => "models/fboom.spr",
        CE_BOMB => "models/pow.spr",
        CE_LBALL_EXPL => "models/Bluexp3.spr",
        CE_FIREWALL_SMALL => "models/firewal1.spr",
        CE_FIREWALL_MEDIUM => "models/firewal5.spr",
        CE_FIREWALL_LARGE => "models/firewal4.spr",
        CE_LSHOCK => "models/vorpshok.mdl",
        _ => return None,
    })
}

/// The sprite a forward-and-back flash draws.
fn flash_model(kind: u8) -> Option<&'static str> {
    Some(match kind {
        CE_WHITE_FLASH => "models/gryspt.spr",
        CE_BLUE_FLASH => "models/bluflash.spr",
        CE_SM_BLUE_FLASH => "models/sm_blue.spr",
        CE_RED_FLASH => "models/redspt.spr",
        _ => return None,
    })
}

/// The models a chunk of `kind` picks from by `final`, each with the bound below which it is
/// taken, the last taken at any value; the skin it wears (H2-21.3). Ice, the meteor and acid
/// have one model each, which [`Client::start_chunks`] sets.
fn chunk_models(kind: u8) -> (&'static [(f64, &'static str)], i32) {
    const GLASS: [(f64, &str); 5] = [
        (0.20, "models/shard1.mdl"),
        (0.40, "models/shard2.mdl"),
        (0.60, "models/shard3.mdl"),
        (0.80, "models/shard4.mdl"),
        (f64::INFINITY, "models/shard5.mdl"),
    ];
    const WOOD: [(f64, &str); 4] = [
        (0.25, "models/splnter1.mdl"),
        (0.50, "models/splnter2.mdl"),
        (0.75, "models/splnter3.mdl"),
        (f64::INFINITY, "models/splnter4.mdl"),
    ];
    const METAL: [(f64, &str); 4] = [
        (0.25, "models/metlchk1.mdl"),
        (0.50, "models/metlchk2.mdl"),
        (0.75, "models/metlchk3.mdl"),
        (f64::INFINITY, "models/metlchk4.mdl"),
    ];
    const FLESH: [(f64, &str); 3] = [
        (0.33, "models/flesh1.mdl"),
        (0.66, "models/flesh2.mdl"),
        (f64::INFINITY, "models/flesh3.mdl"),
    ];
    const STONE: [(f64, &str); 4] = [
        (0.25, "models/schunk1.mdl"),
        (0.50, "models/schunk2.mdl"),
        (0.75, "models/schunk3.mdl"),
        (f64::INFINITY, "models/schunk4.mdl"),
    ];
    const CLAY: [(f64, &str); 4] = [
        (0.25, "models/clshard1.mdl"),
        (0.50, "models/clshard2.mdl"),
        (0.75, "models/clshard3.mdl"),
        (f64::INFINITY, "models/clshard4.mdl"),
    ];
    const LEAVES: [(f64, &str); 3] = [
        (0.33, "models/leafchk1.mdl"),
        (0.66, "models/leafchk2.mdl"),
        (f64::INFINITY, "models/leafchk3.mdl"),
    ];
    const HAY: [(f64, &str); 3] = [
        (0.33, "models/hay1.mdl"),
        (0.66, "models/hay2.mdl"),
        (f64::INFINITY, "models/hay3.mdl"),
    ];
    const CLOTH: [(f64, &str); 3] = [
        (0.33, "models/clthchk1.mdl"),
        (0.66, "models/clthchk2.mdl"),
        (f64::INFINITY, "models/clthchk3.mdl"),
    ];
    const WOOD_LEAF: [(f64, &str); 7] = [
        (0.14, "models/splnter1.mdl"),
        (0.28, "models/leafchk1.mdl"),
        (0.42, "models/splnter2.mdl"),
        (0.56, "models/leafchk2.mdl"),
        (0.70, "models/splnter3.mdl"),
        (0.84, "models/leafchk3.mdl"),
        (f64::INFINITY, "models/splnter4.mdl"),
    ];
    const WOOD_METAL: [(f64, &str); 8] = [
        (0.125, "models/splnter1.mdl"),
        (0.25, "models/metlchk1.mdl"),
        (0.375, "models/splnter2.mdl"),
        (0.50, "models/metlchk2.mdl"),
        (0.625, "models/splnter3.mdl"),
        (0.75, "models/metlchk3.mdl"),
        (0.875, "models/splnter4.mdl"),
        (f64::INFINITY, "models/metlchk4.mdl"),
    ];
    const WOOD_STONE: [(f64, &str); 8] = [
        (0.125, "models/splnter1.mdl"),
        (0.25, "models/schunk1.mdl"),
        (0.375, "models/splnter2.mdl"),
        (0.50, "models/schunk2.mdl"),
        (0.625, "models/splnter3.mdl"),
        (0.75, "models/schunk3.mdl"),
        (0.875, "models/splnter4.mdl"),
        (f64::INFINITY, "models/schunk4.mdl"),
    ];
    const METAL_STONE: [(f64, &str); 8] = [
        (0.125, "models/metlchk1.mdl"),
        (0.25, "models/schunk1.mdl"),
        (0.375, "models/metlchk2.mdl"),
        (0.50, "models/schunk2.mdl"),
        (0.625, "models/metlchk3.mdl"),
        (0.75, "models/schunk3.mdl"),
        (0.875, "models/metlchk4.mdl"),
        (f64::INFINITY, "models/schunk4.mdl"),
    ];
    const METAL_CLOTH: [(f64, &str); 7] = [
        (0.14, "models/metlchk1.mdl"),
        (0.28, "models/clthchk1.mdl"),
        (0.42, "models/metlchk2.mdl"),
        (0.56, "models/clthchk2.mdl"),
        (0.70, "models/metlchk3.mdl"),
        (0.84, "models/clthchk3.mdl"),
        (f64::INFINITY, "models/metlchk4.mdl"),
    ];
    const GREEN_FLESH: [(f64, &str); 3] = [
        (0.33, "models/sflesh1.mdl"),
        (0.66, "models/sflesh2.mdl"),
        (f64::INFINITY, "models/sflesh3.mdl"),
    ];
    match kind {
        THINGTYPE_GLASS | THINGTYPE_REDGLASS | THINGTYPE_CLEARGLASS | THINGTYPE_WEBS => (
            &GLASS,
            match kind {
                THINGTYPE_CLEARGLASS => CLEAR_GLASS_SKIN,
                THINGTYPE_REDGLASS => RED_GLASS_SKIN,
                THINGTYPE_WEBS => WEB_SKIN,
                _ => 0,
            },
        ),
        THINGTYPE_WOOD => (&WOOD, 0),
        THINGTYPE_METAL => (&METAL, 0),
        THINGTYPE_FLESH => (&FLESH, 0),
        THINGTYPE_BROWNSTONE => (&STONE, SECOND_SKIN),
        THINGTYPE_CLAY => (&CLAY, 0),
        THINGTYPE_BONE => (&CLAY, SECOND_SKIN),
        THINGTYPE_LEAVES => (&LEAVES, 0),
        THINGTYPE_HAY => (&HAY, 0),
        THINGTYPE_CLOTH => (&CLOTH, 0),
        THINGTYPE_WOOD_LEAF => (&WOOD_LEAF, 0),
        THINGTYPE_WOOD_METAL => (&WOOD_METAL, 0),
        THINGTYPE_WOOD_STONE => (&WOOD_STONE, 0),
        THINGTYPE_METAL_STONE => (&METAL_STONE, 0),
        THINGTYPE_METAL_CLOTH => (&METAL_CLOTH, 0),
        THINGTYPE_GREENFLESH => (&GREEN_FLESH, 0),
        _ => (&STONE, 0),
    }
}

/// The trail a chunk of `kind` leaves while it moves, and the meteor's, which it leaves
/// stopped or not (H2-21.5).
const fn chunk_trail(kind: u8) -> Option<(Hexen2Trail, Moving)> {
    match kind {
        THINGTYPE_FLESH => Some((Hexen2Trail::Bloodshot, Moving::Only)),
        THINGTYPE_ICE => Some((Hexen2Trail::Ice, Moving::Only)),
        THINGTYPE_ACID | THINGTYPE_GREENFLESH => Some((Hexen2Trail::AcidBall, Moving::Only)),
        THINGTYPE_METEOR => Some((Hexen2Trail::Smoke, Moving::Always)),
        _ => None,
    }
}

/// Whether a chunk's trail needs it moving.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Moving {
    Only,
    Always,
}

impl Hexen2 {
    /// `NewEffectEntity` (H2-21.2): the first free slot, `None` when the visible list is full
    /// or every slot is taken; the entity cleared.
    fn new_effect_entity(&mut self, room: Room) -> Option<EffectEntityId> {
        if room == Room::Full {
            return None;
        }
        let at = self.effects.entities.iter().position(Option::is_none)?;
        let slot = self.effects.entities.get_mut(at)?;
        *slot = Some(EffectEntity::default());
        Some(EffectEntityId(at))
    }

    /// The effect entity `id`.
    fn effect_entity_mut(&mut self, id: EffectEntityId) -> Option<&mut EffectEntity> {
        self.effects.entities.get_mut(id.0).and_then(Option::as_mut)
    }

    /// `r_origin`: the view origin of the frame drawn.
    pub(in crate::client) fn set_view_origin(&mut self, origin: Vec3) {
        self.effects.view_origin = origin;
    }

    /// The effect entity `id`, if it is in use.
    #[must_use]
    pub fn effect_entity(&self, id: EffectEntityId) -> Option<&EffectEntity> {
        self.effects.entities.get(id.0).and_then(Option::as_ref)
    }

    /// `CL_FreeEffect` (H2-21.6): its entities freed and the slot cleared.
    pub(super) fn free_effect(&mut self, slot: EffectSlot) {
        let Some(effect) = self.effects.slots.get_mut(slot.0) else {
            return;
        };
        let held = effect.run.entities();
        *effect = super::ClientEffect::default();
        for id in held {
            if let Some(slot) = self.effects.entities.get_mut(id.0) {
                *slot = None;
            }
        }
    }

    /// The effects and streams that run draw the model that moved by its new number.
    pub(super) fn follow_model(&mut self, moved: MovedModel) {
        let effects = &mut self.effects;
        let drawn = effects.entities.iter_mut().flatten();
        let beams = effects.streams.iter_mut();
        let held = drawn
            .map(|entity| &mut entity.model)
            .chain(beams.flat_map(|stream| &mut stream.models));
        for model in held.filter(|model| **model == moved.from) {
            *model = moved.to;
        }
    }
}

impl Client {
    /// The model `name` loaded with the client's models, and its `numframes`; one the client
    /// could not load is `Host_Error`'s "Mod_ForName: %s not found" (H2-21.1).
    pub(super) fn effect_model(&self, name: &str) -> Result<(ModelIndex, i32), ParseError> {
        let index = self
            .level
            .model_names
            .iter()
            .position(|n| n == name)
            .ok_or_else(|| ParseError::ModelNotFound(name.to_owned()))?;
        let frames = match self
            .level
            .models
            .get(index)
            .and_then(Option::as_ref)
            .map(|m| &m.kind)
        {
            Some(ModelKind::Sprite { frames }) => *frames,
            Some(ModelKind::Animated(model)) => model.animation_count(),
            Some(ModelKind::Alias { frames, .. }) => frames.len(),
            Some(ModelKind::Brush) | None => 1,
        };
        Ok((
            ModelIndex::new(index),
            i32::try_from(frames).unwrap_or(i32::MAX),
        ))
    }

    /// Those of `names` that `models` has, added to the model list after the server's (H2-21.1).
    pub(in crate::client) fn load_client_models(
        &mut self,
        names: impl IntoIterator<Item = &'static str>,
        models: &mut dyn Models,
    ) {
        for name in names {
            if self.level.model_names.iter().any(|n| n == name) {
                continue;
            }
            if let Some(info) = models.describe(name) {
                self.level.model_names.push(name.to_owned());
                self.level.models.push(Some(info));
            }
        }
    }

    /// `CL_ParseEffect`'s entities (H2-21.3) for the effect just read into `slot` of
    /// `h2`: its models, draw flags and starting state; an effect whose entities cannot all be
    /// had is freed at once, `ImmediateFree`.
    #[expect(
        clippy::too_many_lines,
        reason = "CL_ParseEffect's switch sets each type's entities in one place"
    )]
    pub(super) fn start_effect(
        &mut self,
        h2: &mut Hexen2,
        slot: EffectSlot,
        rand: &mut dyn Random,
    ) -> Result<(), ParseError> {
        let Some(effect) = h2.effects.slots.get(slot.0).copied() else {
            return Ok(());
        };
        let Some(params) = effect.params else {
            return Ok(());
        };
        let full = if self.drawn.entities.len() >= self.limits.visedicts {
            Room::Full
        } else {
            Room::Free
        };
        let kind = effect.kind;
        let run = match params {
            EffectParams::Rain { .. } | EffectParams::Snow { .. } => {
                EffectRun::Fall { next_time: 0.0 }
            }
            EffectParams::Fountain { angle, .. } => {
                let (forward, right, up) = angle_vectors(angle);
                EffectRun::Fountain { forward, right, up }
            }
            EffectParams::Quake { .. } => EffectRun::Quake,
            EffectParams::Smoke { origin, frame, .. } => {
                let Some(entity) = h2.new_effect_entity(full) else {
                    h2.free_effect(slot);
                    return Ok(());
                };
                let name = if kind == CE_ONFIRE {
                    let rdm = int_to_float(rand.rand() & FIRE_WALLS_MASK);
                    if rdm < 1.0 {
                        Some("models/firewal1.spr")
                    } else if rdm < 2.0 {
                        Some("models/firewal2.spr")
                    } else {
                        Some("models/firewal3.spr")
                    }
                } else {
                    smoke_model(kind)
                };
                let model = name.map(|n| self.effect_model(n)).transpose()?;
                let Some(ent) = h2.effect_entity_mut(entity) else {
                    return Ok(());
                };
                ent.origin = Vec3::from(origin);
                if let Some((model, numframes)) = model {
                    ent.model = model;
                    ent.numframes = numframes;
                }
                match kind {
                    CE_ACID_MUZZFL => {
                        ent.drawflags = DRF_TRANSLUCENT | MLS_ABSLIGHT;
                        ent.abslight = ACID_MUZZLE_LIGHT;
                    }
                    CE_ONFIRE => {
                        ent.drawflags = DRF_TRANSLUCENT;
                        ent.abslight = FULL_LIGHT;
                        ent.frame = float_to_int(frame);
                    }
                    _ => {}
                }
                if !matches!(kind, CE_REDCLOUD | CE_ACID_MUZZFL | CE_FLAMEWALL) {
                    ent.drawflags = DRF_TRANSLUCENT;
                }
                if kind == CE_FLAMESTREAM {
                    ent.drawflags = DRF_TRANSLUCENT | MLS_ABSLIGHT;
                    ent.abslight = FULL_LIGHT;
                    ent.frame = float_to_int(frame);
                }
                if kind == CE_GHOST {
                    let (model, numframes) = self.effect_model("models/ghost.spr")?;
                    if let Some(ent) = h2.effect_entity_mut(entity) {
                        ent.model = model;
                        ent.numframes = numframes;
                        ent.drawflags = DRF_TRANSLUCENT | MLS_ABSLIGHT;
                        ent.abslight = GHOST_LIGHT;
                    }
                }
                EffectRun::Smoke {
                    entity,
                    time_amount: 0.0,
                }
            }
            EffectParams::Burst { origin } if kind == CE_TELEPORTERPUFFS => {
                let (model, numframes) = self.effect_model("models/telesmk2.spr")?;
                let mut entities = [EffectEntityId::default(); PUFFS];
                let mut velocity = [Vec3::ZERO; PUFFS];
                let mut dir = 0_i32;
                for i in 0..PUFFS {
                    let Some(entity) = h2.new_effect_entity(full) else {
                        h2.free_effect(slot);
                        for id in entities.iter().take(i) {
                            if let Some(slot) = h2.effects.entities.get_mut(id.0) {
                                *slot = None;
                            }
                        }
                        return Ok(());
                    };
                    let (sin, cos) = sin_cos_degrees(int_to_float(dir));
                    if let (Some(e), Some(v)) = (entities.get_mut(i), velocity.get_mut(i)) {
                        *e = entity;
                        *v = Vec3::new(PUFF_SPEED * cos, PUFF_SPEED * sin, 0.0);
                    }
                    dir = dir.wrapping_add(PUFF_TURN);
                    if let Some(ent) = h2.effect_entity_mut(entity) {
                        ent.origin = Vec3::from(origin);
                        ent.model = model;
                        ent.numframes = numframes;
                        ent.drawflags = DRF_TRANSLUCENT;
                    }
                }
                EffectRun::Puffs {
                    entities,
                    velocity,
                    time_amount: 0.0,
                }
            }
            EffectParams::Burst { origin } if flash_model(kind).is_some() => {
                let Some(entity) = h2.new_effect_entity(full) else {
                    h2.free_effect(slot);
                    return Ok(());
                };
                let model = flash_model(kind)
                    .map(|n| self.effect_model(n))
                    .transpose()?;
                if let Some(ent) = h2.effect_entity_mut(entity) {
                    ent.origin = Vec3::from(origin);
                    if let Some((model, numframes)) = model {
                        ent.model = model;
                        ent.numframes = numframes;
                    }
                    ent.drawflags = DRF_TRANSLUCENT;
                }
                EffectRun::Flash {
                    entity,
                    time_amount: 0.0,
                    way: FlashWay::Forward,
                }
            }
            EffectParams::Burst { origin } if burst_model(kind).is_some() => {
                let Some(entity) = h2.new_effect_entity(full) else {
                    h2.free_effect(slot);
                    return Ok(());
                };
                let model = burst_model(kind)
                    .map(|n| self.effect_model(n))
                    .transpose()?;
                if let Some(ent) = h2.effect_entity_mut(entity) {
                    ent.origin = Vec3::from(origin);
                    if let Some((model, numframes)) = model {
                        ent.model = model;
                        ent.numframes = numframes;
                    }
                    match kind {
                        CE_YELLOWRED_FLASH => ent.drawflags = DRF_TRANSLUCENT,
                        CE_ACID_EXPL => {
                            ent.drawflags = MLS_ABSLIGHT;
                            ent.abslight = FULL_LIGHT;
                        }
                        CE_LSHOCK => {
                            ent.drawflags = MLS_TORCH;
                            ent.angles[2] = SHOCK_ROLL;
                            ent.scale = SHOCK_SCALE;
                        }
                        _ => {}
                    }
                }
                if kind == CE_LSHOCK {
                    EffectRun::Shock { entity }
                } else {
                    EffectRun::Burst {
                        entity,
                        time_amount: 0.0,
                    }
                }
            }
            EffectParams::Burst { .. } => {
                if kind == CE_RIDER_DEATH {
                    EffectRun::Rider {
                        time_amount: 0.0,
                        stage: 0,
                    }
                } else {
                    EffectRun::Idle
                }
            }
            EffectParams::GravityWell { .. } => EffectRun::Well { time_amount: 0.0 },
            EffectParams::TeleporterBody { origin, skin, .. } => {
                let Some(entity) = h2.new_effect_entity(full) else {
                    h2.free_effect(slot);
                    return Ok(());
                };
                let (model, numframes) = self.effect_model("models/teleport.mdl")?;
                if let Some(ent) = h2.effect_entity_mut(entity) {
                    ent.origin = Vec3::from(origin);
                    ent.model = model;
                    ent.numframes = numframes;
                    ent.drawflags = SCALE_TYPE_XYONLY | DRF_TRANSLUCENT;
                    ent.scale = BODY_SCALE;
                    ent.skin = float_to_int(skin);
                }
                EffectRun::Body {
                    entity,
                    time_amount: 0.0,
                }
            }
            EffectParams::Missile { origin, .. } => {
                let Some(entity) = h2.new_effect_entity(full) else {
                    h2.free_effect(slot);
                    return Ok(());
                };
                let name = if kind == CE_BONESHRAPNEL {
                    "models/boneshrd.mdl"
                } else {
                    "models/boneshot.mdl"
                };
                let (model, numframes) = self.effect_model(name)?;
                if let Some(ent) = h2.effect_entity_mut(entity) {
                    ent.origin = Vec3::from(origin);
                    ent.model = model;
                    ent.numframes = numframes;
                }
                EffectRun::Missile {
                    entity,
                    time_amount: 0.0,
                }
            }
            EffectParams::Chunk {
                origin,
                kind: thing,
                src_vel,
                count,
            } => match self.start_chunks(h2, (origin, thing, src_vel, count), full, rand)? {
                Some(chunks) => EffectRun::Chunk(chunks),
                None => {
                    h2.free_effect(slot);
                    return Ok(());
                }
            },
        };
        if let Some(effect) = h2.effects.slots.get_mut(slot.0) {
            effect.run = run;
        }
        Ok(())
    }

    /// `CE_CHUNK`'s entities (H2-21.3): at most 16, each scaled, spun and sent off from the
    /// source's velocity by draws, its model picked by `type`; `None` when one cannot be had,
    /// the ones taken freed.
    fn start_chunks(
        &self,
        h2: &mut Hexen2,
        (origin, kind, src_vel, count): ([f32; AXES], u8, [f32; AXES], u8),
        full: Room,
        rand: &mut dyn Random,
    ) -> Result<Option<Chunks>, ParseError> {
        let ave_scale = double_to_float(
            CHUNK_SCALE_BASE + CHUNK_SCALE_PER * (f64::from(count) / CHUNK_SCALE_COUNT),
        );
        let count = usize::from(count).min(MAX_CHUNKS);
        let mut chunks = Chunks {
            kind,
            count,
            time_amount: CHUNK_TIME,
            ..Chunks::default()
        };
        let draw = |rand: &mut dyn Random, n: i32| rand.rand().checked_rem(n).unwrap_or(0);
        for i in 0..count {
            let Some(entity) = h2.new_effect_entity(full) else {
                for id in (Chunks { count: i, ..chunks }).held() {
                    if let Some(slot) = h2.effects.entities.get_mut(id.0) {
                        *slot = None;
                    }
                }
                return Ok(None);
            };
            let speed =
                CHUNK_SPEED_BASE + f64::from(draw(rand, CHUNK_SPEED_STEPS)) / CHUNK_SPEED_STEP;
            let mut velocity = src_vel.map(|v| double_to_float(f64::from(v) * speed));
            for v in &mut velocity {
                *v += int_to_float(draw(rand, CHUNK_SPREAD).wrapping_sub(CHUNK_SPREAD_HALF));
            }
            let mut angles = [0.0; AXES];
            for a in &mut angles {
                *a = int_to_float(draw(rand, CHUNK_TURNS));
            }
            let scale = float_to_int(ave_scale + int_to_float(draw(rand, CHUNK_SCALE_SPREAD)));
            let pick = double_to_float(f64::from(draw(rand, CHUNK_CHOICES)) * CHUNK_CHOICE_STEP);
            let (name, skin, mut drawflags, abslight, frame) = match kind {
                THINGTYPE_ICE => (
                    "models/shard.mdl",
                    0,
                    DRF_TRANSLUCENT | MLS_ABSLIGHT,
                    GHOST_LIGHT,
                    draw(rand, ICE_FRAMES),
                ),
                THINGTYPE_METEOR => ("models/tempmetr.mdl", 0, 0, 0, 0),
                THINGTYPE_ACID => ("models/sucwp2p.mdl", 0, 0, 0, 0),
                _ => {
                    let (table, skin) = chunk_models(kind);
                    let name = table
                        .iter()
                        .find(|(bound, _)| f64::from(pick) < *bound)
                        .map_or("models/schunk4.mdl", |(_, name)| name);
                    (name, skin, 0, 0, 0)
                }
            };
            if matches!(kind, THINGTYPE_CLEARGLASS | THINGTYPE_WEBS) {
                drawflags |= DRF_TRANSLUCENT;
            }
            let (model, numframes) = self.effect_model(name)?;
            if let Some(ent) = h2.effect_entity_mut(entity) {
                ent.origin = Vec3::from(origin);
                ent.angles = angles;
                ent.scale = scale;
                ent.model = model;
                ent.numframes = numframes;
                ent.skin = skin;
                ent.drawflags = drawflags;
                ent.abslight = abslight;
                ent.frame = frame;
            }
            if let (Some(e), Some(v)) = (chunks.entities.get_mut(i), chunks.velocity.get_mut(i)) {
                *e = entity;
                *v = Vec3::from(velocity);
            }
        }
        for spin in &mut chunks.avel {
            for a in spin.iter_mut() {
                *a = int_to_float(draw(rand, CHUNK_SPIN).wrapping_sub(CHUNK_SPIN_HALF));
            }
        }
        Ok(Some(chunks))
    }

    /// `CL_UpdateEffects` (H2-21.4, H2-21.5): each effect in slot order runs its frame of
    /// `cl.time - cl.oldtime`, none when that is 0; the entities still drawn join the visible
    /// list.
    ///
    /// # Errors
    ///
    /// [`ParseError::Particle`] for rain or snow `R_RainEffect` or `R_SnowEffect` would divide
    /// by zero in.
    pub(in crate::client) fn update_effects_hexen2(
        &mut self,
        rand: &mut dyn Random,
    ) -> Result<(), ParseError> {
        let Some(mut h2) = self.state.take_hexen2() else {
            return Ok(());
        };
        let frametime = self.clock.time - self.clock.old_time;
        // H2-21.4: "`if (!frametime) return;`"
        if frametime == 0.0 {
            self.state = GameState::Hexen2(h2);
            return Ok(());
        }
        let result = self.run_effects(&mut h2, frametime, rand);
        self.state = GameState::Hexen2(h2);
        result
    }

    /// Each effect's frame of `frametime` (H2-21.4, H2-21.5).
    #[expect(
        clippy::too_many_lines,
        reason = "CL_UpdateEffects is one switch over the effect types, in uHexen2's order"
    )]
    fn run_effects(
        &mut self,
        h2: &mut Hexen2,
        frametime: f32,
        rand: &mut dyn Random,
    ) -> Result<(), ParseError> {
        let time = self.clock.time;
        for index in 0..h2.effects.slots.len() {
            let Some(effect) = h2.effects.slots.get(index).copied() else {
                break;
            };
            if effect.kind == 0 {
                continue;
            }
            let Some(params) = effect.params else {
                continue;
            };
            let mut run = effect.run;
            let mut links: Vec<EffectEntityId> = Vec::new();
            let mut free = false;
            match (&mut run, params) {
                (
                    EffectRun::Fall { next_time },
                    EffectParams::Rain {
                        min_org,
                        max_org,
                        e_size,
                        dir,
                        color,
                        count,
                        wait,
                    },
                ) => {
                    let org = [min_org[0], min_org[1], max_org[2]];
                    *next_time += frametime;
                    if *next_time >= wait {
                        h2.particles
                            .rain(
                                rand,
                                (time, Vec3::from(org), Vec3::from(e_size)),
                                (float_to_int(dir[0]), float_to_int(dir[1])),
                                color,
                                count,
                            )
                            .map_err(ParseError::Particle)?;
                        *next_time = 0.0;
                    }
                }
                (
                    EffectRun::Fall { next_time },
                    EffectParams::Snow {
                        min_org,
                        max_org,
                        flags,
                        dir,
                        count,
                    },
                ) => {
                    let eye = h2.effects.view_origin;
                    let (min_org, max_org) = (Vec3::from(min_org), Vec3::from(max_org));
                    let mut centre = (min_org + max_org) * SNOW_MIDDLE;
                    centre[Axis::Z] = eye.z();
                    let (_, distance) = normalize_fast(centre - eye);
                    *next_time += frametime;
                    if *next_time >= SNOW_WAIT && distance < SNOW_RANGE {
                        let flags = SnowFlags::new(u8::try_from(flags).unwrap_or(0));
                        h2.particles
                            .snow(
                                rand,
                                (time, min_org, max_org),
                                (flags, Vec3::from(dir)),
                                count,
                                &|p| self.level.leaf_contents(p),
                            )
                            .map_err(ParseError::Particle)?;
                        *next_time = 0.0;
                    }
                }
                (
                    EffectRun::Fountain { forward, right, up },
                    EffectParams::Fountain {
                        pos,
                        movedir,
                        color,
                        count,
                        ..
                    },
                ) => {
                    let [mx, my, mz] = movedir;
                    let corner = |[kx, ky, kz]: [f32; 3]| {
                        (*right * kx * mx + *forward * ky * my + *up * kz * mz) * FOUNTAIN_SCALE
                    };
                    h2.particles.run_effect2(
                        rand,
                        (time, Vec3::from(pos)),
                        (corner(FOUNTAIN_LOW), corner(FOUNTAIN_HIGH)),
                        (color, PT_FASTGRAV, count),
                    );
                }
                (EffectRun::Quake, EffectParams::Quake { origin, radius }) => {
                    h2.particles
                        .quake_effect(rand, time, Vec3::from(origin), radius);
                }
                (
                    EffectRun::Smoke {
                        entity,
                        time_amount,
                    },
                    EffectParams::Smoke {
                        velocity,
                        framelength,
                        ..
                    },
                ) => {
                    *time_amount += frametime;
                    // H2-21.5: "`if (!smoketime) smoketime = HX_FRAME_TIME;`"
                    let smoketime = if framelength == 0.0 {
                        SMOKE_FRAME_TIME
                    } else {
                        framelength
                    };
                    if let Some(ent) = h2.effect_entity_mut(*entity) {
                        ent.origin = ent
                            .origin
                            .scaled_add(frametime / smoketime, Vec3::from(velocity));
                        while *time_amount >= smoketime {
                            ent.frame = ent.frame.wrapping_add(1);
                            *time_amount -= smoketime;
                        }
                        free = ent.frame >= ent.numframes;
                    }
                    links.push(*entity);
                }
                (
                    EffectRun::Burst {
                        entity,
                        time_amount,
                    },
                    _,
                ) => {
                    *time_amount += frametime;
                    let step = if effect.kind == CE_BG_CIRCLE_EXP {
                        SLOW_FRAME_TIME
                    } else {
                        HX_FRAME_TIME
                    };
                    if let Some(ent) = h2.effect_entity_mut(*entity) {
                        while f64::from(*time_amount) >= step {
                            ent.frame = ent.frame.wrapping_add(1);
                            *time_amount = double_to_float(f64::from(*time_amount) - step);
                        }
                        free = ent.frame >= ent.numframes;
                    }
                    links.push(*entity);
                }
                (EffectRun::Shock { entity }, _) => {
                    if let Some(ent) = h2.effect_entity_mut(*entity) {
                        ent.skin = match ent.skin {
                            0 => 1,
                            1 => 0,
                            other => other,
                        };
                        ent.scale = ent.scale.wrapping_sub(SHOCK_SHRINK);
                        free = ent.scale <= SHOCK_GONE;
                    }
                    links.push(*entity);
                }
                (
                    EffectRun::Flash {
                        entity,
                        time_amount,
                        way,
                    },
                    _,
                ) => {
                    *time_amount += frametime;
                    if let Some(ent) = h2.effect_entity_mut(*entity) {
                        while f64::from(*time_amount) >= HX_FRAME_TIME {
                            match way {
                                FlashWay::Forward if ent.frame >= ent.numframes.wrapping_sub(1) => {
                                    *way = FlashWay::Back;
                                    ent.frame = ent.frame.wrapping_sub(1);
                                }
                                FlashWay::Forward => ent.frame = ent.frame.wrapping_add(1),
                                FlashWay::Back => ent.frame = ent.frame.wrapping_sub(1),
                            }
                            *time_amount = double_to_float(f64::from(*time_amount) - HX_FRAME_TIME);
                        }
                        free = ent.frame <= 0 && *way == FlashWay::Back;
                    }
                    links.push(*entity);
                }
                (EffectRun::Rider { time_amount, stage }, EffectParams::Burst { origin }) => {
                    *time_amount += frametime;
                    if *time_amount >= RIDER_STAGE_TIME {
                        *stage = stage.wrapping_add(1);
                        *time_amount -= RIDER_STAGE_TIME;
                    }
                    let org = circle(Vec3::from(origin), *time_amount);
                    if *stage <= RIDER_LAST_COUNT {
                        h2.particles
                            .rider(rand, time, stage.wrapping_add(1), Vec3::from(org));
                    } else {
                        h2.particles.rider(rand, time, 0, Vec3::from(org));
                        if *stage == RIDER_FLASH_STAGE {
                            self.view.rider_flash();
                        } else if *stage > RIDER_LAST_STAGE {
                            free = true;
                        }
                    }
                }
                (
                    EffectRun::Well { time_amount },
                    EffectParams::GravityWell {
                        origin,
                        color,
                        lifetime,
                    },
                ) => {
                    *time_amount += frametime * WELL_SPEED;
                    if *time_amount >= 1.0 {
                        *time_amount -= 1.0;
                    }
                    let org = circle(Vec3::from(origin), *time_amount);
                    if lifetime < time {
                        free = true;
                    } else {
                        let count = rand.rand().checked_rem(WELL_COUNTS).unwrap_or(0);
                        h2.particles
                            .gravity_well(rand, (time, Vec3::from(org)), count, color);
                    }
                }
                (
                    EffectRun::Puffs {
                        entities,
                        velocity,
                        time_amount,
                    },
                    _,
                ) => {
                    *time_amount += frametime;
                    let [first, ..] = *entities;
                    let Some(lead) = h2.effect_entity_mut(first) else {
                        continue;
                    };
                    while f64::from(*time_amount) >= HX_FRAME_TIME {
                        lead.frame = lead.frame.wrapping_add(1);
                        *time_amount = double_to_float(f64::from(*time_amount) - HX_FRAME_TIME);
                    }
                    let cur_frame = lead.frame;
                    if cur_frame >= lead.numframes {
                        free = true;
                    } else {
                        for (id, v) in entities.iter().zip(velocity.iter()) {
                            if let Some(ent) = h2.effect_entity_mut(*id) {
                                ent.origin =
                                    ent.origin.scaled_add(frametime / TELEPORTER_FRAME_TIME, *v);
                                ent.frame = cur_frame;
                            }
                            links.push(*id);
                        }
                    }
                }
                (
                    EffectRun::Body {
                        entity,
                        time_amount,
                    },
                    _,
                ) => {
                    *time_amount += frametime;
                    if let Some(ent) = h2.effect_entity_mut(*entity) {
                        while f64::from(*time_amount) >= HX_FRAME_TIME {
                            ent.scale = ent.scale.wrapping_sub(BODY_SHRINK);
                            *time_amount = double_to_float(f64::from(*time_amount) - HX_FRAME_TIME);
                        }
                        ent.angles[1] += BODY_TURN;
                        free = ent.scale <= BODY_GONE;
                    }
                    links.push(*entity);
                }
                (
                    EffectRun::Missile {
                        entity,
                        time_amount,
                    },
                    EffectParams::Missile {
                        velocity,
                        avelocity,
                        ..
                    },
                ) => {
                    *time_amount += frametime;
                    if let Some(ent) = h2.effect_entity_mut(*entity) {
                        for (a, v) in ent.angles.iter_mut().zip(avelocity) {
                            *a += frametime * v;
                        }
                        ent.origin = ent.origin.scaled_add(frametime, Vec3::from(velocity));
                    }
                    links.push(*entity);
                }
                (EffectRun::Chunk(chunks), _) => {
                    chunks.time_amount -= frametime;
                    if chunks.time_amount < 0.0 {
                        free = true;
                    } else {
                        let trail = chunk_trail(chunks.kind);
                        let last = chunks.time_amount < frametime * CHUNK_LAST_FRAMES;
                        for i in 0..chunks.count {
                            let (Some(&id), Some(velocity)) =
                                (chunks.entities.get(i), chunks.velocity.get_mut(i))
                            else {
                                break;
                            };
                            let spin = chunks
                                .avel
                                .get(i.checked_rem(CHUNK_SPINS).unwrap_or(0))
                                .copied()
                                .unwrap_or_default();
                            let Some(ent) = h2.effect_entity_mut(id) else {
                                continue;
                            };
                            let oldorg = ent.origin;
                            ent.origin = ent.origin.scaled_add(frametime, *velocity);
                            let moving = self.level.leaf_contents(ent.origin) == CONTENTS_EMPTY;
                            if moving {
                                for (a, s) in ent.angles.iter_mut().zip(spin) {
                                    *a += frametime * s;
                                }
                            } else {
                                ent.origin = oldorg;
                                *velocity = Vec3::ZERO;
                            }
                            if last {
                                ent.scale = double_to_int(f64::from(ent.scale) * CHUNK_SHRINK);
                            }
                            let origin = ent.origin;
                            links.push(id);
                            velocity[Axis::Z] -= frametime * CHUNK_GRAVITY;
                            if let Some((trail, need)) = trail
                                && (moving || need == Moving::Always)
                            {
                                h2.particles
                                    .rocket_trail(rand, time, (oldorg, origin), trail);
                            }
                        }
                    }
                }
                _ => {}
            }
            if free {
                h2.free_effect(EffectSlot(index));
                continue;
            }
            if let Some(slot) = h2.effects.slots.get_mut(index) {
                slot.run = run;
            }
            for id in links {
                self.link_effect_entity(h2, id);
            }
        }
        Ok(())
    }

    /// The poses of an effect's or a stream's entity drawing `model` at `frame`, its lerp
    /// reset: `None` for a model not an alias model.
    pub(super) fn effect_poses(&self, model: ModelIndex, frame: i32) -> Option<PoseBlend> {
        let info = self
            .level
            .models
            .get(model.get())
            .and_then(Option::as_ref)?;
        matches!(info.kind, ModelKind::Alias { .. }).then(|| {
            let mut entity = Entity::new();
            entity.model = model.get();
            entity.frame = frame;
            entity.lerpflags.reset_anim = true;
            entity.setup_alias_frame(info, self.clock.time, self.settings.lerp)
        })
    }

    /// `CL_LinkEntity`: effect entity `id` joins the visible list while it has room.
    fn link_effect_entity(&mut self, h2: &Hexen2, id: EffectEntityId) {
        if self.drawn.entities.len() >= self.limits.visedicts {
            return;
        }
        let Some(ent) = h2.effect_entity(id) else {
            return;
        };
        let poses = self.effect_poses(ent.model, ent.frame);
        self.drawn.entities.push(SceneEntity {
            paint: Paint::default(),
            entity: EntitySlot::NONE,
            model: ent.model,
            origin: ent.origin,
            angles: ent.angles,
            frame: ent.frame,
            skin: ent.skin,
            poses,
            looks: Some(DrawLooks {
                scale: ent.scale,
                drawflags: ent.drawflags,
                abslight: ent.abslight,
                colorshade: 0,
            }),
            ..SceneEntity::default()
        });
    }
}

/// `org[0] += sinval * 30; org[1] += cosval * 30;` of `q_sincosrad (time_amount * 2 * M_PI)`:
/// the rider's and the well's point on their circle (H2-21.5).
fn circle(origin: Vec3, time_amount: f32) -> [f32; AXES] {
    let (sin, cos) = sin_cos(double_to_float(
        f64::from(time_amount * 2.0) * core::f64::consts::PI,
    ));
    [
        origin.x() + sin * RIDER_RADIUS,
        origin.y() + cos * RIDER_RADIUS,
        origin.z(),
    ]
}

/// `q_sincosdeg` of the GL build: `ang*M_PI*2 / 360` kept in a float, its double sine and
/// cosine each kept in a float.
fn sin_cos_degrees(degrees: f32) -> (f32, f32) {
    sin_cos(double_to_float(
        f64::from(degrees) * core::f64::consts::PI * 2.0 / f64::from(DEGREES_IN_TURN),
    ))
}
