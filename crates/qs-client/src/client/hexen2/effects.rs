// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_effect.c, CL_ParseEffect
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_tent.c, CL_ParseTEnt, ParseStream, NewStream
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/r_part.c, R_ParseParticleEffect2, R_ParseParticleEffect3, R_ParseParticleEffect4

//! Hexen II's effects, streams and particle requests as its client reads them (H2-18.10 to
//! H2-18.12).

use qc_builtins::hexen2_effects::{EffectParams, EffectShape};
use qc_vm::convert::double_to_float;
use qs_sim::protocol::hexen2::PROTOCOL_RAVEN_111;

use super::super::{
    Client, Event, KNIGHTSPIKE_EFFECT, ParseError, TE_EXPLOSION, TE_GUNSHOT, TE_KNIGHTSPIKE,
    TE_LAVASPLASH, TE_LIGHTNING1, TE_LIGHTNING2, TE_LIGHTNING3, TE_SPIKE, TE_SUPERSPIKE,
    TE_TELEPORT, TE_WIZSPIKE, WIZSPIKE_EFFECT,
};
use super::Hexen2;
use crate::message::Reader;
use crate::models::Random;
use crate::view::AXES;

/// `STREAM_ATTACHED`: the stream's source follows its entity (H2-18.12).
const STREAM_ATTACHED: i32 = 16;
/// `tag = flags&15`.
const STREAM_TAG_MASK: i32 = 15;
/// `duration = (float)MSG_ReadByte()*0.05`.
const STREAM_DURATION_STEP: f64 = 0.05;

/// The `TE_STREAM_*` types, in `cl_tent.c`'s order, each read by `ParseStream`.
const TE_STREAM_LIGHTNING_SMALL: i32 = 24;
const TE_STREAM_CHAIN: i32 = 25;
const TE_STREAM_SUNSTAFF1: i32 = 26;
const TE_STREAM_SUNSTAFF2: i32 = 27;
const TE_STREAM_LIGHTNING: i32 = 28;
const TE_STREAM_COLORBEAM: i32 = 29;
const TE_STREAM_ICECHUNKS: i32 = 30;
const TE_STREAM_GAZE: i32 = 31;
const TE_STREAM_FAMINE: i32 = 32;

/// The particles a message asked for, which `r_part.c` runs (H2-18.11).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParticleRequest {
    /// `svc_particle2`, `R_RunParticleEffect2`.
    Box {
        /// `org`.
        origin: [f32; AXES],
        /// `dmin` and `dmax`.
        min: [f32; AXES],
        max: [f32; AXES],
        /// The colour short.
        color: i32,
        /// The `ptype_t` byte.
        effect: i32,
        /// The count byte.
        count: i32,
    },
    /// `svc_particle3`, `R_RunParticleEffect3`.
    Cube {
        /// `org`.
        origin: [f32; AXES],
        /// The box's bytes.
        size: [i32; AXES],
        /// The colour short.
        color: i32,
        /// The `ptype_t` byte.
        effect: i32,
        /// The count byte.
        count: i32,
    },
    /// `svc_particle4`, `R_RunParticleEffect4`.
    Sphere {
        /// `org`.
        origin: [f32; AXES],
        /// The radius byte.
        radius: i32,
        /// The colour short.
        color: i32,
        /// The `ptype_t` byte.
        effect: i32,
        /// The count byte.
        count: i32,
    },
    /// `svc_raineffect`, `R_RainEffect`.
    Rain {
        /// `org`.
        origin: [f32; AXES],
        /// `e_size`.
        size: [f32; AXES],
        /// `x_dir` and `y_dir`, each an angle kept in an `int`.
        x_dir: i32,
        y_dir: i32,
        /// The colour short.
        color: i32,
        /// The count short.
        count: i32,
    },
    /// `svc_particle_explosion`, `R_ColoredParticleExplosion`.
    Explosion {
        /// `org`.
        origin: [f32; AXES],
        /// The colour, radius and counter shorts.
        color: i32,
        radius: i32,
        counter: i32,
    },
}

/// The model of a `TE_STREAM_*`, which `ParseStream` loads (H2-18.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamKind {
    /// `TE_STREAM_CHAIN`, `models/stchain.mdl`.
    Chain,
    /// `TE_STREAM_SUNSTAFF1`, `models/stsunsf1.mdl` to `stsunsf4.mdl`.
    Sunstaff1,
    /// `TE_STREAM_SUNSTAFF2`, `models/stsunsf5.mdl`, `stsunsf3.mdl` and `stsunsf4.mdl`.
    Sunstaff2,
    /// `TE_STREAM_LIGHTNING`, `models/stlghtng.mdl`.
    Lightning,
    /// `TE_STREAM_LIGHTNING_SMALL`, `models/stltng2.mdl`.
    LightningSmall,
    /// `TE_STREAM_FAMINE`, `models/fambeam.mdl`.
    Famine,
    /// `TE_STREAM_COLORBEAM`, `models/stclrbm.mdl`.
    ColorBeam,
    /// `TE_STREAM_ICECHUNKS`, `models/stice.mdl`.
    IceChunks,
    /// `TE_STREAM_GAZE`, `models/stmedgaz.mdl`.
    Gaze,
}

impl StreamKind {
    /// The stream of temporary entity `kind`, `None` for one that is not a stream.
    const fn of(kind: i32) -> Option<Self> {
        Some(match kind {
            TE_STREAM_CHAIN => Self::Chain,
            TE_STREAM_SUNSTAFF1 => Self::Sunstaff1,
            TE_STREAM_SUNSTAFF2 => Self::Sunstaff2,
            TE_STREAM_LIGHTNING => Self::Lightning,
            TE_STREAM_LIGHTNING_SMALL => Self::LightningSmall,
            TE_STREAM_FAMINE => Self::Famine,
            TE_STREAM_COLORBEAM => Self::ColorBeam,
            TE_STREAM_ICECHUNKS => Self::IceChunks,
            TE_STREAM_GAZE => Self::Gaze,
            _ => return None,
        })
    }
}

/// The entity number a stream belongs to, as the message's short gives it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamOwner(i32);

impl StreamOwner {
    /// The entity's number.
    #[must_use]
    pub const fn number(self) -> i32 {
        self.0
    }
}

/// `stream_t`: a beam drawn from a source to a destination until it ends (H2-18.12).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stream {
    /// Its model, `models[0]`; `None` for a slot never used.
    pub kind: Option<StreamKind>,
    /// The entity it belongs to.
    pub entity: StreamOwner,
    /// `flags&15`, which tells the entity's streams apart.
    pub tag: i32,
    /// The flags byte.
    pub flags: i32,
    /// The colour beam's skin.
    pub skin: i32,
    /// Where it starts and ends.
    pub source: [f32; AXES],
    pub dest: [f32; AXES],
    /// An attached stream's source less its entity's origin.
    pub offset: [f32; AXES],
    /// When it ends.
    pub end_time: f32,
    /// `lastTrailTime`.
    pub last_trail_time: f32,
}

/// `cl.Effects[i]`: an effect's type, 0 for a free slot, and what `CL_ParseEffect` read
/// (H2-18.10).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClientEffect {
    /// The `CE_*` type.
    pub kind: u8,
    /// Its parameters.
    pub params: Option<EffectParams>,
}

impl Hexen2 {
    /// `CL_ParseEffect` (H2-18.10): the slot and the type, then what the type's shape reads,
    /// the smoke's frame only under a protocol above 18.
    pub(super) fn read_effect(&mut self, r: &mut Reader<'_>) -> Result<(), ParseError> {
        let index = r.byte();
        let kind = r.byte_u8();
        let shape = EffectShape::of(kind).ok_or_else(|| ParseError::Effect(i32::from(kind)))?;
        let params = r.effect_params(shape, self.protocol);
        if let Some(slot) = usize::try_from(index)
            .ok()
            .and_then(|i| self.effects.get_mut(i))
        {
            *slot = ClientEffect {
                kind,
                params: Some(params),
            };
        }
        Ok(())
    }

    /// `NewStream`: the stream of `entity` with `tag`, else one free or ended by `time`.
    pub(super) fn new_stream(
        &mut self,
        entity: StreamOwner,
        tag: i32,
        time: f32,
    ) -> Option<&mut Stream> {
        let at = self
            .streams
            .iter()
            .position(|s| s.entity == entity && s.tag == tag)
            .or_else(|| {
                self.streams
                    .iter()
                    .position(|s| s.kind.is_none() || s.end_time < time)
            })?;
        self.streams.get_mut(at)
    }
}

impl Reader<'_> {
    /// What `CL_ParseEffect` reads for `shape`, as `SV_SendEffect` writes it (H2-7.3, H2-18.10).
    pub(super) fn effect_params(&mut self, shape: EffectShape, protocol: i32) -> EffectParams {
        let r = self;
        let coords = |r: &mut Reader<'_>| [r.coord(), r.coord(), r.coord()];
        let floats = |r: &mut Reader<'_>| [r.float(), r.float(), r.float()];
        match shape {
            EffectShape::Rain => EffectParams::Rain {
                min_org: coords(r),
                max_org: coords(r),
                e_size: coords(r),
                dir: coords(r),
                color: r.short(),
                count: r.short(),
                wait: r.float(),
            },
            EffectShape::Snow => EffectParams::Snow {
                min_org: coords(r),
                max_org: coords(r),
                flags: r.byte(),
                dir: coords(r),
                count: r.byte(),
            },
            EffectShape::Fountain => EffectParams::Fountain {
                pos: coords(r),
                angle: [r.angle(), r.angle(), r.angle()],
                movedir: coords(r),
                color: r.short(),
                count: r.byte(),
            },
            EffectShape::Quake => EffectParams::Quake {
                origin: coords(r),
                radius: r.float(),
            },
            EffectShape::Smoke | EffectShape::MissionSmoke => EffectParams::Smoke {
                origin: coords(r),
                velocity: floats(r),
                framelength: r.float(),
                // "smoke frame is a mission pack thing only."
                frame: if protocol > PROTOCOL_RAVEN_111 {
                    r.float()
                } else {
                    0.0
                },
            },
            EffectShape::Burst | EffectShape::RiderDeath => {
                EffectParams::Burst { origin: coords(r) }
            }
            EffectShape::GravityWell => EffectParams::GravityWell {
                origin: coords(r),
                color: r.short(),
                lifetime: r.float(),
            },
            EffectShape::TeleporterBody => EffectParams::TeleporterBody {
                origin: coords(r),
                velocity: floats(r),
                skin: r.float(),
            },
            EffectShape::Missile => EffectParams::Missile {
                origin: coords(r),
                velocity: floats(r),
                angle: floats(r),
                avelocity: floats(r),
            },
            EffectShape::Chunk => EffectParams::Chunk {
                origin: coords(r),
                kind: r.byte_u8(),
                src_vel: coords(r),
                count: r.byte_u8(),
            },
        }
    }
}

impl Client {
    /// Hexen II's `CL_ParseTEnt` (H2-18.12): Quake's spikes, gunshot, explosion, lava splash
    /// and teleport; the wizard's and knight's spikes with no sound; the lightning read and
    /// dropped; the streams; any other type an error.
    pub(super) fn temp_entity_hexen2(
        &mut self,
        h2: &mut Hexen2,
        r: &mut Reader<'_>,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let kind = r.byte();
        match kind {
            TE_SPIKE | TE_SUPERSPIKE | TE_GUNSHOT | TE_EXPLOSION | TE_LAVASPLASH | TE_TELEPORT => {
                self.temp_entity(kind, r, rand, events)
            }
            TE_WIZSPIKE | TE_KNIGHTSPIKE => {
                let pos = [r.coord(), r.coord(), r.coord()];
                let (color, count) = if kind == TE_WIZSPIKE {
                    WIZSPIKE_EFFECT
                } else {
                    KNIGHTSPIKE_EFFECT
                };
                self.particles
                    .run_effect(rand, self.time, pos, [0.0; AXES], color, count);
                Ok(())
            }
            TE_LIGHTNING1 | TE_LIGHTNING2 | TE_LIGHTNING3 => {
                r.short();
                for _ in 0..AXES * 2 {
                    r.coord();
                }
                Ok(())
            }
            _ => {
                let stream = StreamKind::of(kind).ok_or(ParseError::TempEntity(kind))?;
                self.parse_stream(h2, r, stream, kind, events);
                Ok(())
            }
        }
    }

    /// `ParseStream` (H2-18.12): the entity, the flags whose low four bits are the tag, the
    /// duration in twentieths, a colour beam's skin, the source and the destination; kept in
    /// the entity's stream of that tag, else a free one, else "stream list overflow".
    pub(super) fn parse_stream(
        &mut self,
        h2: &mut Hexen2,
        r: &mut Reader<'_>,
        stream: StreamKind,
        kind: i32,
        events: &mut Vec<Event>,
    ) {
        let entity = StreamOwner(r.short());
        let flags = r.byte();
        let tag = flags & STREAM_TAG_MASK;
        let duration = double_to_float(f64::from(r.byte()) * STREAM_DURATION_STEP);
        let skin = if kind == TE_STREAM_COLORBEAM {
            r.byte()
        } else {
            0
        };
        let source = [r.coord(), r.coord(), r.coord()];
        let dest = [r.coord(), r.coord(), r.coord()];
        let origin = usize::try_from(entity.number())
            .ok()
            .and_then(|e| self.entities.get(e))
            .map_or([0.0; AXES], |e| e.origin);
        let time = self.time;
        let Some(slot) = h2.new_stream(entity, tag, time) else {
            events.push(Event::Print(b"stream list overflow\n".to_vec()));
            return;
        };
        let offset = if flags & STREAM_ATTACHED != 0 {
            let mut offset = slot.offset;
            for ((o, s), e) in offset.iter_mut().zip(source).zip(origin) {
                *o = s - e;
            }
            offset
        } else {
            slot.offset
        };
        *slot = Stream {
            kind: Some(stream),
            entity,
            tag,
            flags,
            skin,
            source,
            dest,
            offset,
            end_time: time + duration,
            last_trail_time: 0.0,
        };
    }
}
