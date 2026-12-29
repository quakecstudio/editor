// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_effect.c, SV_ParseEffect, SV_SendEffect

//! One effect, with the values that its message carries.

use qc_vm::convert::float_to_int;

use super::shape::EffectShape;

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
    pub(super) fn parse(shape: EffectShape, arguments: &EffectArguments) -> Self {
        let [_, p1, p2, p3, p4, p5, p6, p7] = *arguments;
        let float = |v: [f32; 3]| v[0];
        let int = |v: [f32; 3]| float_to_int(v[0]);
        let byte = |v: [f32; 3]| float_to_int(v[0]).to_le_bytes()[0];
        match shape {
            EffectShape::Rain => Self::Rain {
                min_org: p1,
                max_org: p2,
                e_size: p3,
                dir: p4,
                color: int(p5),
                count: int(p6),
                wait: float(p7),
            },
            EffectShape::Snow => Self::Snow {
                min_org: p1,
                max_org: p2,
                flags: int(p3),
                dir: p4,
                count: int(p5),
            },
            EffectShape::Fountain => Self::Fountain {
                pos: p1,
                angle: p2,
                movedir: p3,
                color: int(p4),
                count: int(p5),
            },
            EffectShape::Quake => Self::Quake {
                origin: p1,
                radius: float(p2),
            },
            EffectShape::Smoke => Self::Smoke {
                origin: p1,
                velocity: p2,
                framelength: float(p3),
                frame: 0.0,
            },
            EffectShape::MissionSmoke => Self::Smoke {
                origin: p1,
                velocity: p2,
                framelength: MISSION_SMOKE_FRAMELENGTH,
                frame: float(p3),
            },
            EffectShape::Burst | EffectShape::RiderDeath => Self::Burst { origin: p1 },
            EffectShape::GravityWell => Self::GravityWell {
                origin: p1,
                color: int(p2),
                lifetime: float(p3),
            },
            EffectShape::TeleporterBody => Self::TeleporterBody {
                origin: p1,
                velocity: p2,
                skin: float(p3),
            },
            EffectShape::Missile => Self::Missile {
                origin: p1,
                velocity: p2,
                angle: p3,
                avelocity: p2,
            },
            EffectShape::Chunk => Self::Chunk {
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
    pub(super) kind: u8,
    pub(super) params: Option<EffectParams>,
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
        let shape = EffectShape::of(self.kind)?;
        if !shape.tested() {
            return None;
        }
        let distance = match shape {
            EffectShape::Quake => QUAKE_TEST_DISTANCE,
            EffectShape::TeleporterBody => TELEPORTER_TEST_DISTANCE,
            EffectShape::Burst if self.kind == CE_TELEPORTERPUFFS => TELEPORTER_TEST_DISTANCE,
            EffectShape::Missile | EffectShape::Chunk => MISSILE_TEST_DISTANCE,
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
