// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_effect.c, SV_ParseEffect, SV_SendEffect, SV_ClearEffects, SV_SaveEffects, SV_LoadEffects
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/pr_cmds.c, PF_starteffect, PF_endeffect

//! Hexen II's client effects, `sv.Effects` (H2-7): the slots `starteffect` fills and
//! `endeffect` frees, the size of the message each sends, and their text in a level's saved
//! state (H2-15).

use qc_vm::convert::{double_to_float, float_to_int};
use qs_bytes::stdio::{Conversion, Scan, format_f};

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
/// A vector's components.
const COMPONENTS: usize = 3;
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
    pub const fn of(kind: u8) -> Option<Self> {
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
    fn parse(shape: EffectShape, arguments: &EffectArguments) -> Self {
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
    /// To each client near enough, on its own datagram, which `EngineState` does not keep.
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
        let shape = EffectShape::of(kind);
        // expire_time is a float, so sv.time + n rounds to it.
        let expire_time = shape
            .and_then(EffectShape::life)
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

    /// `SV_SaveEffects` (H2-15.1, H2-15.2): `Effects: <count>`, then for each slot holding an
    /// effect, in order, `Effect: <slot> <type> <expire_time>: ` and its fields.
    ///
    /// # Errors
    ///
    /// [`EffectsFileError::BadType`] for a slot whose type has no layout.
    pub fn save(&self) -> Result<String, EffectsFileError> {
        let held = self.slots.iter().filter(|slot| slot.kind != 0).count();
        let mut text = EffectsText(format!("Effects: {held}\n"));
        for (index, slot) in self.slots.iter().enumerate() {
            if slot.kind == 0 {
                continue;
            }
            text.int(format_args!("Effect: {index} {}", slot.kind), End::Space);
            text.float(slot.expire_time, End::Nothing);
            text.0.push_str(": ");
            text.params(slot.params.ok_or(EffectsFileError::BadType)?);
        }
        Ok(text.0)
    }

    /// `SV_LoadEffects` (H2-15.3 to H2-15.5): every slot cleared, then the count and each
    /// effect read from `scan`.
    ///
    /// # Errors
    ///
    /// [`EffectsFileError`] as `Host_Error` would stop the load.
    pub fn load(scan: &mut Scan<'_>) -> Result<Self, EffectsFileError> {
        let mut effects = Self::default();
        let total = match scan.scanf(b"Effects: %d\n").as_slice() {
            [Conversion::Int(total)] => *total,
            _ => return Err(EffectsFileError::Unreadable),
        };
        let total = usize::try_from(total)
            .ok()
            .filter(|&total| total <= H2_MAX_EFFECTS)
            .ok_or(EffectsFileError::BadCount)?;
        for _ in 0..total {
            let index = match scan.scanf(b"Effect: %d ").as_slice() {
                [Conversion::Int(index)] => *index,
                _ => return Err(EffectsFileError::Unreadable),
            };
            let slot = usize::try_from(index)
                .ok()
                .and_then(|index| effects.slots.get_mut(index))
                .ok_or(EffectsFileError::BadIndex)?;
            let header = scan.scanf(b"%d %f: ");
            let mut reader = EffectsReader {
                scan,
                failed: header.len() != 2,
            };
            // The type is an `int`: one past a byte is no type's.
            let kind = match header.first() {
                Some(Conversion::Int(kind)) => u8::try_from(*kind).ok(),
                _ => Some(slot.kind),
            };
            if let Some(Conversion::Float(expire_time)) = header.get(1) {
                slot.expire_time = *expire_time;
            }
            let (kind, shape) = kind
                .and_then(|kind| Some((kind, EffectShape::of(kind)?)))
                .ok_or(EffectsFileError::BadType)?;
            let params = reader.params(shape);
            if reader.failed {
                return Err(EffectsFileError::Unreadable);
            }
            slot.kind = kind;
            slot.params = Some(params);
        }
        Ok(effects)
    }
}

/// Why `SV_SaveEffects` or `SV_LoadEffects` stopped (H2-15.1 to H2-15.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectsFileError {
    /// `"%s: bad type"`: a slot or a read entry whose type has no layout.
    BadType,
    /// `"Error while loading effects."`: a count, an index or a field that does not read.
    Unreadable,
    /// `"%s: bad numeffects"`: a count below 0 or above `MAX_EFFECTS`.
    BadCount,
    /// `"%s: bad index"`: an index outside the slots.
    BadIndex,
}

impl core::fmt::Display for EffectsFileError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::BadType => "bad type",
            Self::Unreadable => "Error while loading effects.",
            Self::BadCount => "bad numeffects",
            Self::BadIndex => "bad index",
        })
    }
}

impl core::error::Error for EffectsFileError {}

/// What ends a field `SV_SaveEffects` writes: a space, or the line's end.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Space,
    Line,
    Nothing,
}

impl End {
    const fn text(self) -> &'static str {
        match self {
            Self::Space => " ",
            Self::Line => "\n",
            Self::Nothing => "",
        }
    }
}

/// `SV_SaveEffects`' text as it is written.
struct EffectsText(String);

impl EffectsText {
    /// `fprintf(FH, "%f<end>", value)`.
    fn float(&mut self, value: f32, end: End) {
        self.0.push_str(&format_f(f64::from(value)));
        self.0.push_str(end.text());
    }

    /// `%f ` of each component.
    fn vector(&mut self, value: [f32; 3]) {
        for component in value {
            self.float(component, End::Space);
        }
    }

    /// The origin's three components, the last ended by `end`.
    fn origin(&mut self, [x, y, z]: [f32; 3], end: End) {
        self.float(x, End::Space);
        self.float(y, End::Space);
        self.float(z, end);
    }

    /// `fprintf(FH, "%d<end>", value)`, or `%u` of an unsigned one.
    fn int(&mut self, value: impl core::fmt::Display, end: End) {
        self.0.push_str(&value.to_string());
        self.0.push_str(end.text());
    }

    /// What `SV_SaveEffects` writes after an effect's header (H2-15.2).
    fn params(&mut self, params: EffectParams) {
        match params {
            EffectParams::Rain {
                min_org,
                max_org,
                e_size,
                dir,
                color,
                count,
                wait,
            } => {
                for v in [min_org, max_org, e_size, dir] {
                    self.vector(v);
                }
                self.int(color, End::Space);
                self.int(count, End::Space);
                self.float(wait, End::Line);
            }
            EffectParams::Snow {
                min_org,
                max_org,
                flags,
                dir,
                count,
            } => {
                self.vector(min_org);
                self.vector(max_org);
                self.int(flags, End::Space);
                self.vector(dir);
                // "a linefeed is missing here. not adding it so as not to break existing saves."
                self.int(count, End::Space);
            }
            EffectParams::Fountain {
                pos,
                angle,
                movedir,
                color,
                count,
            } => {
                for v in [pos, angle, movedir] {
                    self.vector(v);
                }
                self.int(color, End::Space);
                self.int(count, End::Line);
            }
            EffectParams::Quake { origin, radius } => {
                self.vector(origin);
                self.float(radius, End::Line);
            }
            EffectParams::Smoke {
                origin,
                velocity,
                framelength,
                frame,
            } => {
                self.vector(origin);
                self.vector(velocity);
                // Protocol 19 is above PROTOCOL_RAVEN_111: the mission pack's frame is written.
                self.float(framelength, End::Space);
                self.float(frame, End::Line);
            }
            EffectParams::Burst { origin } | EffectParams::TeleporterBody { origin, .. } => {
                self.origin(origin, End::Line);
            }
            EffectParams::GravityWell {
                origin,
                color,
                lifetime,
            } => {
                // "%f" then "%d" then "%f\n": no space parts them.
                self.origin(origin, End::Nothing);
                self.int(color, End::Nothing);
                self.float(lifetime, End::Line);
            }
            EffectParams::Missile {
                origin,
                velocity,
                angle,
                avelocity,
            } => {
                for v in [origin, velocity, angle, avelocity] {
                    self.vector(v);
                }
            }
            EffectParams::Chunk {
                origin,
                kind,
                src_vel,
                count,
            } => {
                self.vector(origin);
                self.int(kind, End::Space);
                self.vector(src_vel);
                self.int(count, End::Space);
            }
        }
    }
}

/// How `SV_LoadEffects` reads one effect's fields: each `fscanf` of one conversion, any that
/// does not store a value counted (`err += fscanf(...) != 1`).
struct EffectsReader<'s, 'a> {
    scan: &'s mut Scan<'a>,
    failed: bool,
}

impl EffectsReader<'_, '_> {
    /// `fscanf(FH, format, &value)` of a `%f`, 0 when it fails.
    fn float(&mut self, format: &[u8]) -> f32 {
        match self.scan.scanf(format).as_slice() {
            [Conversion::Float(value)] => *value,
            _ => {
                self.failed = true;
                0.0
            }
        }
    }

    /// Three `%f ` reads.
    fn vector(&mut self) -> [f32; 3] {
        [(); COMPONENTS].map(|()| self.float(b"%f "))
    }

    /// An origin: `%f `, `%f ` and the last with `last`.
    fn origin(&mut self, last: &[u8]) -> [f32; 3] {
        let x = self.float(b"%f ");
        let y = self.float(b"%f ");
        [x, y, self.float(last)]
    }

    /// `fscanf(FH, format, &value)` of a `%d`, 0 when it fails.
    fn int(&mut self, format: &[u8]) -> i32 {
        match self.scan.scanf(format).as_slice() {
            [Conversion::Int(value)] => *value,
            _ => {
                self.failed = true;
                0
            }
        }
    }

    /// `fscanf(FH, "%u ", &u)` stored as `u & 0xff`.
    fn byte(&mut self) -> u8 {
        match self.scan.scanf(b"%u ").as_slice() {
            [Conversion::Unsigned(value)] => value.to_le_bytes()[0],
            _ => {
                self.failed = true;
                0
            }
        }
    }

    /// A smoke's frame length and frame (H2-15.4): `%f`, then one byte; a line's end means the
    /// 1.11 layout, frame 0, every line end after it passed over; anything else, the end of the
    /// file included, is followed by ` %f\n`, the byte itself lost.
    fn smoke_frame(&mut self) -> (f32, f32) {
        let framelength = self.float(b"%f");
        let eol = |byte: u8| byte == b'\n' || byte == b'\r';
        match self.scan.getc() {
            Some(byte) if eol(byte) => {
                while let Some(next) = self.scan.getc() {
                    if !eol(next) {
                        self.scan.ungetc(Some(next));
                        break;
                    }
                }
                (framelength, 0.0)
            }
            _ => (framelength, self.float(b" %f\n")),
        }
    }

    /// The fields `SV_LoadEffects` reads for `shape` (H2-15.3, H2-15.4).
    fn params(&mut self, shape: EffectShape) -> EffectParams {
        match shape {
            EffectShape::Rain => EffectParams::Rain {
                min_org: self.vector(),
                max_org: self.vector(),
                e_size: self.vector(),
                dir: self.vector(),
                color: self.int(b"%d "),
                count: self.int(b"%d "),
                wait: self.float(b"%f\n"),
            },
            EffectShape::Snow => EffectParams::Snow {
                min_org: self.vector(),
                max_org: self.vector(),
                flags: self.int(b"%d "),
                dir: self.vector(),
                count: self.int(b"%d "),
            },
            EffectShape::Fountain => EffectParams::Fountain {
                pos: self.vector(),
                angle: self.vector(),
                movedir: self.vector(),
                color: self.int(b"%d "),
                count: self.int(b"%d\n"),
            },
            EffectShape::Quake => EffectParams::Quake {
                origin: self.vector(),
                radius: self.float(b"%f\n"),
            },
            EffectShape::Smoke | EffectShape::MissionSmoke => {
                let origin = self.vector();
                let velocity = self.vector();
                let (framelength, frame) = self.smoke_frame();
                EffectParams::Smoke {
                    origin,
                    velocity,
                    framelength,
                    frame,
                }
            }
            EffectShape::Burst | EffectShape::RiderDeath => EffectParams::Burst {
                origin: self.origin(b"%f\n"),
            },
            EffectShape::GravityWell => EffectParams::GravityWell {
                origin: self.origin(b"%f"),
                color: self.int(b"%d"),
                lifetime: self.float(b"%f\n"),
            },
            // Only the origin is saved; the rest of a cleared slot is 0.
            EffectShape::TeleporterBody => EffectParams::TeleporterBody {
                origin: self.origin(b"%f\n"),
                velocity: [0.0; COMPONENTS],
                skin: 0.0,
            },
            EffectShape::Missile => EffectParams::Missile {
                origin: self.vector(),
                velocity: self.vector(),
                angle: self.vector(),
                avelocity: self.vector(),
            },
            EffectShape::Chunk => EffectParams::Chunk {
                origin: self.vector(),
                kind: self.byte(),
                src_vel: self.vector(),
                count: self.byte(),
            },
        }
    }
}

#[cfg(test)]
mod tests;
