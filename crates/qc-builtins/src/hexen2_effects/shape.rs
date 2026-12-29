// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_effect.c, SV_SendEffect

//! What kind of effect each number is: how long it lasts, and how many bytes its message has.

/// Bytes every `svc_start_effect` starts with: the message, the slot and the type (H2-7.3).
const START_HEADER_BYTES: usize = 3;

/// A coordinate's bytes, `MSG_WriteCoord`.
const COORD: usize = 2;

/// A float's bytes, `MSG_WriteFloat`.
const FLOAT: usize = 4;

/// A short's bytes, `MSG_WriteShort`.
const SHORT: usize = 2;

/// A vector's components.
pub(super) const COMPONENTS: usize = 3;

/// A vector of coordinates.
const COORDS: usize = COMPONENTS * COORD;

/// A vector of floats.
const FLOATS: usize = COMPONENTS * FLOAT;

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
pub enum EffectShape {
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

impl EffectShape {
    /// The shape of effect type `kind`, `None` for one `SV_ParseEffect` calls a bad type and
    /// `CL_ParseEffect` reads nothing of.
    #[must_use]
    pub(super) const fn of(kind: u8) -> Option<Self> {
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
    pub(super) const fn life(self) -> Option<f64> {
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
    pub(super) const fn tested(self) -> bool {
        !matches!(
            self,
            Self::Rain | Self::Snow | Self::Fountain | Self::RiderDeath | Self::GravityWell
        )
    }

    /// The bytes of its `svc_start_effect` under protocol 19 (H2-7.3).
    pub(super) const fn bytes(self) -> usize {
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
