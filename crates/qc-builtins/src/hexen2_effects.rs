// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_effect.c, SV_ParseEffect, SV_SendEffect, SV_ClearEffects
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/pr_cmds.c, PF_starteffect, PF_endeffect

//! Hexen II's client effects, `sv.Effects` (H2-7): the slots `starteffect` fills and
//! `endeffect` frees, and the size of the message each sends.

use qc_vm::convert::{double_to_float, float_to_int};

use crate::error::RuntimeError;

/// `MAX_EFFECTS`: the slots of `sv.Effects` (H2-7.1).
pub const H2_MAX_EFFECTS: usize = 256;

/// Bytes every `svc_start_effect` starts with: the message, the slot and the type (H2-7.3).
const START_HEADER_BYTES: usize = 3;
/// Bytes of `svc_end_effect` and the slot (H2-7.4).
pub const H2_END_EFFECT_BYTES: usize = 2;
/// A coordinate's bytes, `MSG_WriteCoord`.
const COORD: usize = 2;
/// A float's bytes, `MSG_WriteFloat`.
const FLOAT: usize = 4;
/// A short's bytes, `MSG_WriteShort`.
const SHORT: usize = 2;
/// A vector of coordinates.
const COORDS: usize = 3 * COORD;
/// A vector of floats.
const FLOATS: usize = 3 * FLOAT;

/// Rain: four coordinate vectors, the colour and count shorts, the wait float (H2-7.3).
const RAIN_BYTES: usize = START_HEADER_BYTES + 4 * COORDS + 2 * SHORT + FLOAT;
/// Snow: two vectors, the flags byte, the direction, the count byte (H2-7.3).
const SNOW_BYTES: usize = START_HEADER_BYTES + 3 * COORDS + 2;
/// A fountain: the position, three angle bytes, the direction, the colour short, the count
/// byte (H2-7.3).
const FOUNTAIN_BYTES: usize = START_HEADER_BYTES + 2 * COORDS + 3 + SHORT + 1;
/// A quake: the origin and the radius float (H2-7.3).
const QUAKE_BYTES: usize = START_HEADER_BYTES + COORDS + FLOAT;
/// Smoke: the origin, the velocity, the frame length and the mission pack's frame (H2-7.3).
const SMOKE_BYTES: usize = START_HEADER_BYTES + COORDS + FLOATS + FLOAT + FLOAT;
/// An origin alone (H2-7.3).
const BURST_BYTES: usize = START_HEADER_BYTES + COORDS;
/// A gravity well: the origin, the colour short and the lifetime float (H2-7.3).
const GRAVITY_WELL_BYTES: usize = START_HEADER_BYTES + COORDS + SHORT + FLOAT;
/// A teleporter body: the origin, a velocity and the skin float (H2-7.3).
const TELEPORTER_BODY_BYTES: usize = START_HEADER_BYTES + COORDS + FLOATS + FLOAT;
/// A bone missile: the origin, the velocity, the angle and the angular velocity (H2-7.3).
const MISSILE_BYTES: usize = START_HEADER_BYTES + COORDS + 3 * FLOATS;
/// A chunk: the origin, the type byte, the source velocity and the count byte (H2-7.3).
const CHUNK_BYTES: usize = START_HEADER_BYTES + 2 * COORDS + 2;

/// How long an effect of each lasting kind holds its slot after it starts, in seconds
/// (H2-7.2).
const BRIEF: f64 = 1.0;
/// The bone missiles' life (H2-7.2).
const MISSILE_LIFE: f64 = 10.0;
/// A chunk's life (H2-7.2).
const CHUNK_LIFE: f64 = 3.0;

/// What `SV_ParseEffect` stores and `SV_SendEffect` sends for an effect type: the `CE_`
/// numbers in each group (H2-7.2, H2-7.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// `CE_RAIN` 1.
    Rain,
    /// `CE_SNOW` 43.
    Snow,
    /// `CE_FOUNTAIN` 2.
    Fountain,
    /// `CE_QUAKE` 3.
    Quake,
    /// The smoke kinds: an origin, a velocity, the frame length its third argument and the
    /// frame 0.
    Smoke,
    /// The mission pack's smoke kinds: an origin, a velocity, the frame length 0.05 and the
    /// frame its third argument.
    MissionSmoke,
    /// An origin alone: the explosions, sparks and flashes, and `CE_TELEPORTERPUFFS` 38.
    Burst,
    /// `CE_RIDER_DEATH` 18: an origin, held until `endeffect`.
    RiderDeath,
    /// `CE_GRAVITYWELL` 44.
    GravityWell,
    /// `CE_TELEPORTERBODY` 39.
    TeleporterBody,
    /// `CE_BONESHARD` 40 and `CE_BONESHRAPNEL` 41.
    Missile,
    /// `CE_CHUNK` 55.
    Chunk,
}

impl Shape {
    /// The shape of effect type `kind`, `None` for one `SV_ParseEffect` calls a bad type.
    const fn of(kind: u8) -> Option<Self> {
        Some(match kind {
            1 => Self::Rain,
            2 => Self::Fountain,
            3 => Self::Quake,
            4 | 20..=23 | 26 | 27 | 35 | 37 => Self::Smoke,
            42 | 46 | 59 | 60 | 62 => Self::MissionSmoke,
            5..=17 | 19 | 24 | 25 | 28..=34 | 36 | 38 | 45 | 47..=54 | 56..=58 | 61 => Self::Burst,
            18 => Self::RiderDeath,
            39 => Self::TeleporterBody,
            40 | 41 => Self::Missile,
            43 => Self::Snow,
            44 => Self::GravityWell,
            55 => Self::Chunk,
            _ => return None,
        })
    }

    /// How long the slot is held, `expire_time = sv.time + n`; `None` for a kind held until
    /// `endeffect` (H2-7.2).
    const fn life(self) -> Option<f64> {
        match self {
            Self::Rain
            | Self::Snow
            | Self::Fountain
            | Self::Quake
            | Self::RiderDeath
            | Self::GravityWell => None,
            Self::Smoke | Self::MissionSmoke | Self::Burst | Self::TeleporterBody => Some(BRIEF),
            Self::Missile => Some(MISSILE_LIFE),
            Self::Chunk => Some(CHUNK_LIFE),
        }
    }

    /// Whether `SV_SendEffect` sends it to each client near enough when `sv_ce_scale` is
    /// above 0, rather than to the reliable datagram (H2-7.3).
    const fn tested(self) -> bool {
        !matches!(
            self,
            Self::Rain | Self::Snow | Self::Fountain | Self::RiderDeath | Self::GravityWell
        )
    }

    /// The bytes of its `svc_start_effect` under protocol 19 (H2-7.3).
    const fn bytes(self) -> usize {
        match self {
            Self::Rain => RAIN_BYTES,
            Self::Snow => SNOW_BYTES,
            Self::Fountain => FOUNTAIN_BYTES,
            Self::Quake => QUAKE_BYTES,
            Self::Smoke | Self::MissionSmoke => SMOKE_BYTES,
            Self::Burst | Self::RiderDeath => BURST_BYTES,
            Self::GravityWell => GRAVITY_WELL_BYTES,
            Self::TeleporterBody => TELEPORTER_BODY_BYTES,
            Self::Missile => MISSILE_BYTES,
            Self::Chunk => CHUNK_BYTES,
        }
    }
}

/// One slot of `sv.Effects`: its type, 0 when free, when it expires, 0 for never, and what
/// `SV_ParseEffect` stored, `None` for a type it calls bad.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Slot {
    kind: u8,
    expire_time: f32,
    params: Option<EffectParams>,
}

/// `OFS_PARM0` to `OFS_PARM7`, as `starteffect` reads them: each a vector, `G_FLOAT` its
/// first component (H2-7.2).
pub type EffectArguments = [[f32; 3]; EFFECT_ARGUMENTS];

/// The parameters `starteffect` reads, `OFS_PARM0` to `OFS_PARM7`.
pub const EFFECT_ARGUMENTS: usize = 8;

/// The mission pack's smoke frame length, `framelength = 0.05` (H2-7.2).
const MISSION_SMOKE_FRAMELENGTH: f32 = 0.05;

/// What `SV_ParseEffect` stores of an effect in its slot's union, and `SV_SendEffect` sends
/// (H2-7.2, H2-7.3): the floats it copies, and the `int` and `unsigned char` fields as C
/// converts the float to them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EffectParams {
    /// `CE_RAIN`: `Rain.min_org`, `max_org`, `e_size`, `dir`, `color`, `count` and `wait`.
    Rain {
        min_org: [f32; 3],
        max_org: [f32; 3],
        e_size: [f32; 3],
        dir: [f32; 3],
        color: i32,
        count: i32,
        wait: f32,
    },
    /// `CE_SNOW`: `Rain.min_org`, `max_org`, `flags`, `dir` and `count`.
    Snow {
        min_org: [f32; 3],
        max_org: [f32; 3],
        flags: i32,
        dir: [f32; 3],
        count: i32,
    },
    /// `CE_FOUNTAIN`: `Fountain.pos`, `angle`, `movedir`, `color` and `cnt`.
    Fountain {
        pos: [f32; 3],
        angle: [f32; 3],
        movedir: [f32; 3],
        color: i32,
        count: i32,
    },
    /// `CE_QUAKE`: `Quake.origin` and `radius`.
    Quake { origin: [f32; 3], radius: f32 },
    /// The smoke kinds: `Smoke.origin`, `velocity`, `framelength` and `frame`.
    Smoke {
        origin: [f32; 3],
        velocity: [f32; 3],
        framelength: f32,
        frame: f32,
    },
    /// An origin alone: the explosions, sparks and flashes, `CE_RIDER_DEATH` and
    /// `CE_TELEPORTERPUFFS`.
    Burst { origin: [f32; 3] },
    /// `CE_GRAVITYWELL`: `RD.origin`, `color` and `lifetime`.
    GravityWell {
        origin: [f32; 3],
        color: i32,
        lifetime: f32,
    },
    /// `CE_TELEPORTERBODY`: `Teleporter.origin`, `velocity[0]` and `skinnum`.
    TeleporterBody {
        origin: [f32; 3],
        velocity: [f32; 3],
        skin: f32,
    },
    /// `CE_BONESHARD` and `CE_BONESHRAPNEL`: `Missile.origin`, `velocity`, `angle` and
    /// `avelocity`, which `SV_ParseEffect` copies from the velocity's argument.
    Missile {
        origin: [f32; 3],
        velocity: [f32; 3],
        angle: [f32; 3],
        avelocity: [f32; 3],
    },
    /// `CE_CHUNK`: `Chunk.origin`, `type`, `srcVel` and `numChunks`.
    Chunk {
        origin: [f32; 3],
        kind: u8,
        src_vel: [f32; 3],
        count: u8,
    },
}

impl EffectParams {
    /// What `SV_ParseEffect` stores for `shape` from `arguments` (H2-7.2).
    fn parse(shape: Shape, arguments: &EffectArguments) -> Self {
        let [_, p1, p2, p3, p4, p5, p6, p7] = *arguments;
        let float = |v: [f32; 3]| v[0];
        let int = |v: [f32; 3]| float_to_int(v[0]);
        let byte = |v: [f32; 3]| float_to_int(v[0]).to_le_bytes()[0];
        match shape {
            Shape::Rain => Self::Rain {
                min_org: p1,
                max_org: p2,
                e_size: p3,
                dir: p4,
                color: int(p5),
                count: int(p6),
                wait: float(p7),
            },
            Shape::Snow => Self::Snow {
                min_org: p1,
                max_org: p2,
                flags: int(p3),
                dir: p4,
                count: int(p5),
            },
            Shape::Fountain => Self::Fountain {
                pos: p1,
                angle: p2,
                movedir: p3,
                color: int(p4),
                count: int(p5),
            },
            Shape::Quake => Self::Quake {
                origin: p1,
                radius: float(p2),
            },
            Shape::Smoke => Self::Smoke {
                origin: p1,
                velocity: p2,
                framelength: float(p3),
                frame: 0.0,
            },
            Shape::MissionSmoke => Self::Smoke {
                origin: p1,
                velocity: p2,
                framelength: MISSION_SMOKE_FRAMELENGTH,
                frame: float(p3),
            },
            Shape::Burst | Shape::RiderDeath => Self::Burst { origin: p1 },
            Shape::GravityWell => Self::GravityWell {
                origin: p1,
                color: int(p2),
                lifetime: float(p3),
            },
            Shape::TeleporterBody => Self::TeleporterBody {
                origin: p1,
                velocity: p2,
                skin: float(p3),
            },
            Shape::Missile => Self::Missile {
                origin: p1,
                velocity: p2,
                angle: p3,
                avelocity: p2,
            },
            Shape::Chunk => Self::Chunk {
                origin: p1,
                kind: byte(p2),
                src_vel: p3,
                count: byte(p4),
            },
        }
    }
}

/// An effect held in a slot: its type and what `SV_ParseEffect` stored (H2-7.2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effect {
    kind: u8,
    params: Option<EffectParams>,
}

impl Effect {
    /// Its type, the `CE_` number.
    #[must_use]
    pub const fn kind(self) -> u8 {
        self.kind
    }

    /// What `SV_ParseEffect` stored, `None` for a type `SV_SendEffect` calls bad.
    #[must_use]
    pub const fn params(self) -> Option<EffectParams> {
        self.params
    }

    /// `SV_SendEffect`'s `TestO1` and `TestDistance` (H2-7.3): where a client must be near,
    /// and how near before `sv_ce_scale`, for a kind sent to each client; `None` for the
    /// kinds always sent to the reliable datagram.
    #[must_use]
    pub fn test(self) -> Option<([f32; 3], f32)> {
        let shape = Shape::of(self.kind)?;
        if !shape.tested() {
            return None;
        }
        let distance = match shape {
            Shape::Quake => QUAKE_TEST_DISTANCE,
            Shape::TeleporterBody => TELEPORTER_TEST_DISTANCE,
            Shape::Burst if self.kind == CE_TELEPORTERPUFFS => TELEPORTER_TEST_DISTANCE,
            Shape::Missile | Shape::Chunk => MISSILE_TEST_DISTANCE,
            _ => NEAR_TEST_DISTANCE,
        };
        let origin = match self.params? {
            EffectParams::Quake { origin, .. }
            | EffectParams::Smoke { origin, .. }
            | EffectParams::Burst { origin }
            | EffectParams::GravityWell { origin, .. }
            | EffectParams::TeleporterBody { origin, .. }
            | EffectParams::Missile { origin, .. }
            | EffectParams::Chunk { origin, .. } => origin,
            EffectParams::Rain { .. }
            | EffectParams::Snow { .. }
            | EffectParams::Fountain { .. } => {
                return None;
            }
        };
        Some((origin, distance))
    }
}

/// `CE_TELEPORTERPUFFS`, a burst tested at the teleporter's distance (H2-7.3).
const CE_TELEPORTERPUFFS: u8 = 38;
/// `TestDistance` of `CE_QUAKE` (H2-7.3).
const QUAKE_TEST_DISTANCE: f32 = 700.0;
/// `TestDistance` of the smoke, the explosions, the sparks and the flashes (H2-7.3).
const NEAR_TEST_DISTANCE: f32 = 250.0;
/// `TestDistance` of the teleporter's puffs and body (H2-7.3).
const TELEPORTER_TEST_DISTANCE: f32 = 350.0;
/// `TestDistance` of the bone missiles and the chunks (H2-7.3).
const MISSILE_TEST_DISTANCE: f32 = 600.0;

/// A slot of `sv.Effects`, 0 to 255 (H2-7.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectSlot(usize);

impl EffectSlot {
    /// The slot's place, the value `starteffect` returns.
    #[must_use]
    pub const fn index(self) -> usize {
        self.0
    }
}

/// Where `starteffect`'s message goes (H2-7.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectSend {
    /// `bytes` to the reliable datagram.
    Reliable {
        /// The message's bytes.
        bytes: usize,
    },
    /// To each client near enough, on its own datagram, which the mock does not keep.
    Clients,
}

/// The effect slots, `sv.Effects`, all free at a new map (`SV_ClearEffects`, H2-7.1).
#[derive(Clone, Debug, PartialEq)]
pub struct Effects {
    slots: Vec<Slot>,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            slots: vec![Slot::default(); H2_MAX_EFFECTS],
        }
    }
}

impl Effects {
    /// `starteffect(type, ...)`, `SV_ParseEffect` (H2-7.2): the first slot that is free or
    /// expired by `now` takes effect type `kind`, expiring as its kind does; the slot, and
    /// where its message goes with `sv_ce_scale` at `ce_scale` (H2-7.3).
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Hexen2EffectsFull`] with no slot free, and
    /// [`RuntimeError::Hexen2BadEffect`] for a type no kind has, after the slot took it.
    pub fn start(
        &mut self,
        kind: u8,
        arguments: &EffectArguments,
        now: f64,
        ce_scale: f32,
    ) -> Result<(EffectSlot, EffectSend), RuntimeError> {
        let index = self
            .slots
            .iter()
            .position(|slot| {
                slot.kind == 0 || (slot.expire_time != 0.0 && f64::from(slot.expire_time) <= now)
            })
            .ok_or(RuntimeError::Hexen2EffectsFull)?;
        let shape = Shape::of(kind);
        // expire_time is a float, so sv.time + n rounds to it.
        let expire_time = shape
            .and_then(Shape::life)
            .map_or(0.0, |life| double_to_float(now + life));
        if let Some(slot) = self.slots.get_mut(index) {
            *slot = Slot {
                kind,
                expire_time,
                params: shape.map(|shape| EffectParams::parse(shape, arguments)),
            };
        }
        let shape = shape.ok_or(RuntimeError::Hexen2BadEffect { slot: index })?;
        let send = if ce_scale > 0.0 && shape.tested() {
            EffectSend::Clients
        } else {
            EffectSend::Reliable {
                bytes: shape.bytes(),
            }
        };
        Ok((EffectSlot(index), send))
    }

    /// `endeffect(e, slot)`, `PF_endeffect` (H2-7.4): frees slot `argument`, the float
    /// truncated, and says whether it held an effect, whose end is then sent.
    pub fn end(&mut self, argument: i32) -> bool {
        let slot = usize::try_from(argument)
            .ok()
            .and_then(|index| self.slots.get_mut(index));
        match slot {
            Some(slot) if slot.kind != 0 => {
                slot.kind = 0;
                true
            }
            _ => false,
        }
    }

    /// The type in `slot`, 0 when free (H2-7.1).
    #[must_use]
    pub fn kind(&self, slot: EffectSlot) -> Option<u8> {
        self.slots.get(slot.0).map(|held| held.kind)
    }

    /// The slot `starteffect` returned as `value`, `None` for a value no slot has.
    #[must_use]
    pub fn returned(&self, value: f32) -> Option<EffectSlot> {
        usize::try_from(float_to_int(value))
            .ok()
            .filter(|&index| index < self.slots.len())
            .map(EffectSlot)
    }

    /// The effect in `slot`, `None` when it is free (H2-7.1).
    #[must_use]
    pub fn effect(&self, slot: EffectSlot) -> Option<Effect> {
        self.slots
            .get(slot.0)
            .filter(|held| held.kind != 0)
            .map(|held| Effect {
                kind: held.kind,
                params: held.params,
            })
    }

    /// Every slot holding an effect, in order, as `SV_UpdateEffects` sends them (H2-13.17):
    /// one that has expired too, until a new effect takes its slot.
    pub fn held(&self) -> impl Iterator<Item = (EffectSlot, Effect)> + '_ {
        (0..self.slots.len()).filter_map(|index| {
            let slot = EffectSlot(index);
            self.effect(slot).map(|effect| (slot, effect))
        })
    }
}
