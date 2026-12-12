// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_tent.c, CL_UpdateTEnts, NewStreamEntity

//! Hexen II's streams as they are drawn (H2-21.7): a beam of entities every 30 units from
//! the source to the destination, each frame.

use qc_vm::convert::{double_to_int, int_to_float};

use super::super::{Client, EntitySlot, GameState, ModelIndex};
use super::{Hexen2, StreamKind};
use crate::models::Random;
use crate::particles::hexen2::{normalize_fast, q_sqrt};
use crate::scene::{DrawLooks, SceneEntity};
use crate::view::{AXES, FULL_TURN, HALF_TURN};

#[cfg(test)]
mod tests;

/// `MAX_STREAM_ENTITIES`: the entities the streams draw each frame (H2-21.7).
const MAX_STREAM_ENTITIES: usize = 128;
/// `STREAM_ATTACHED`.
const STREAM_ATTACHED: i32 = 16;
/// A lightning stream fades for "`stream->endTime + 0.25`" past its end.
const LIGHTNING_FADE: f64 = 0.25;
/// The pitch of a stream straight up or down.
const PITCH_UP: f32 = 90.0;
const PITCH_DOWN: f32 = 270.0;
/// The units between a stream's entities, "`org[j] += dist[j]*30`".
const STREAM_STEP: f32 = 30.0;
/// The ice chunks' start: "`(int)(cl.time*40)%30`".
const ICE_RATE: f64 = 40.0;
const ICE_OFFSETS: i32 = 30;
/// The rolls: the sunstaff's "`(int)(cl.time*10)%360`" and "`(int)(cl.time*50)%360`", and
/// "`rand() % 360`".
const SLOW_ROLL_RATE: f64 = 10.0;
const FAST_ROLL_RATE: f64 = 50.0;
const ROLLS: i32 = 360;
/// The frames: the second sunstaff's "`(int)(cl.time*10)%8`", the gaze's
/// "`(int)(cl.time*40)%36`", the lightning's "`rand() % 6`" and the ice's "`rand() % 5`".
const SUNSTAFF_FRAME_RATE: f64 = 10.0;
const SUNSTAFF_FRAMES: i32 = 8;
const GAZE_FRAME_RATE: f64 = 40.0;
const GAZE_FRAMES: i32 = 36;
const LIGHTNING_FRAMES: i32 = 6;
const ICE_FRAMES: i32 = 5;
/// Every stream's light, and a fading lightning's "`128 + (stream->endTime - cl.time)*192`".
const STREAM_LIGHT: i32 = 128;
const FADE_LIGHT: f64 = 192.0;
/// The sunstaff's trail every "`lastTrailTime+0.2`", and its ends' scales
/// "`80 + (rand() & 15)`" and "`150 + (rand() & 15)`".
const TRAIL_WAIT: f64 = 0.2;
const END_SCALE: i32 = 80;
const FLARE_SCALE: i32 = 150;
const SCALE_SPREAD_MASK: i32 = 15;
/// `MLS_ABSLIGHT` and `DRF_TRANSLUCENT`.
const MLS_ABSLIGHT: i32 = 7;
const DRF_TRANSLUCENT: i32 = 128;

/// One entity a stream draws.
#[derive(Clone, Copy)]
struct StreamEntity {
    model: ModelIndex,
    origin: [f32; AXES],
    angles: [f32; AXES],
    frame: i32,
    skin: i32,
    looks: DrawLooks,
}

impl StreamEntity {
    /// An entity of `model` at `origin`, lit at 128, translucent or not.
    const fn lit(model: ModelIndex, origin: [f32; AXES], translucent: Translucent) -> Self {
        Self {
            model,
            origin,
            angles: [0.0; AXES],
            frame: 0,
            skin: 0,
            looks: DrawLooks {
                scale: 0,
                drawflags: match translucent {
                    Translucent::Yes => MLS_ABSLIGHT | DRF_TRANSLUCENT,
                    Translucent::No => MLS_ABSLIGHT,
                },
                abslight: STREAM_LIGHT,
                colorshade: 0,
            },
        }
    }
}

/// Whether a stream's entity is drawn translucent.
#[derive(Clone, Copy)]
enum Translucent {
    Yes,
    No,
}

impl Client {
    /// `CL_UpdateTEnts` (H2-21.7): each stream alive, or a lightning within 0.25 of its end,
    /// drawn as entities every 30 units, at most 128 a frame; the sunstaff's trail and ends.
    /// Returns how many it drew.
    pub(in crate::client) fn update_streams_hexen2(&mut self, rand: &mut dyn Random) -> usize {
        let Some(mut h2) = self.state.take_hexen2() else {
            return 0;
        };
        let count = self.run_streams(&mut h2, rand);
        self.state = GameState::Hexen2(h2);
        count
    }

    /// Each stream's entities (H2-21.7); the frame ends where the entities run out.
    fn run_streams(&mut self, h2: &mut Hexen2, rand: &mut dyn Random) -> usize {
        let time = self.time;
        let mut count = 0;
        for i in 0..h2.streams.len() {
            let Some(stream) = h2.streams.get_mut(i) else {
                break;
            };
            let Some(kind) = stream.kind else {
                continue;
            };
            let lightning = matches!(kind, StreamKind::Lightning | StreamKind::LightningSmall);
            let ended = stream.end_time < time;
            if ended
                && (!lightning || f64::from(stream.end_time) + LIGHTNING_FADE < f64::from(time))
            {
                continue;
            }
            if stream.flags & STREAM_ATTACHED != 0 && !ended {
                let owner = usize::try_from(stream.entity.number())
                    .ok()
                    .and_then(|e| self.entities.get(e))
                    .map_or([0.0; AXES], |e| e.origin);
                for ((s, o), offset) in stream.source.iter_mut().zip(owner).zip(stream.offset) {
                    *s = o + offset;
                }
            }
            let [sx, sy, sz] = stream.source;
            let [dx, dy, dz] = stream.dest;
            let dist = [dx - sx, dy - sy, dz - sz];
            let (yaw, pitch) = if dist[1] == 0.0 && dist[0] == 0.0 {
                (0.0, if dist[2] > 0.0 { PITCH_UP } else { PITCH_DOWN })
            } else {
                let degrees = |y: f32, x: f32| {
                    let mut a = int_to_float(double_to_int(
                        f64::from(y).atan2(f64::from(x)) * f64::from(HALF_TURN)
                            / core::f64::consts::PI,
                    ));
                    if a < 0.0 {
                        a += FULL_TURN;
                    }
                    a
                };
                let forward = q_sqrt(dist[0] * dist[0] + dist[1] * dist[1]);
                (degrees(dist[1], dist[0]), degrees(dist[2], forward))
            };
            let mut org = stream.source;
            let (unit, mut d) = normalize_fast(dist);
            if kind == StreamKind::IceChunks {
                let offset = double_to_int(f64::from(time) * ICE_RATE).wrapping_rem(ICE_OFFSETS);
                for (o, u) in org.iter_mut().zip(unit) {
                    *o += u * int_to_float(offset);
                }
            }
            let roll =
                |rate: f64| int_to_float(double_to_int(f64::from(time) * rate).wrapping_rem(ROLLS));
            let draw = |rand: &mut dyn Random, n: i32| rand.rand().checked_rem(n).unwrap_or(0);
            let [beam, second, end, flare] = stream.models;
            while d > 0.0 {
                if !self.stream_room(count) {
                    return count;
                }
                let mut ent = StreamEntity::lit(beam, org, Translucent::No);
                ent.angles = [pitch, yaw, 0.0];
                match kind {
                    StreamKind::Chain => {}
                    StreamKind::ColorBeam => ent.skin = stream.skin,
                    StreamKind::Sunstaff1 => ent.angles[2] = roll(SLOW_ROLL_RATE),
                    StreamKind::Sunstaff2 => {
                        ent.angles[2] = roll(SLOW_ROLL_RATE);
                        ent.frame = double_to_int(f64::from(time) * SUNSTAFF_FRAME_RATE)
                            .wrapping_rem(SUNSTAFF_FRAMES);
                    }
                    StreamKind::Lightning | StreamKind::LightningSmall if ended => {
                        ent.looks.drawflags = MLS_ABSLIGHT | DRF_TRANSLUCENT;
                        ent.looks.abslight = double_to_int(
                            f64::from(STREAM_LIGHT)
                                + f64::from(stream.end_time - time) * FADE_LIGHT,
                        );
                    }
                    StreamKind::Lightning | StreamKind::LightningSmall => {
                        ent.angles[2] = int_to_float(draw(rand, ROLLS));
                        ent.frame = draw(rand, LIGHTNING_FRAMES);
                    }
                    StreamKind::Famine => ent.angles[2] = int_to_float(draw(rand, ROLLS)),
                    StreamKind::Gaze => {
                        ent.frame = double_to_int(f64::from(time) * GAZE_FRAME_RATE)
                            .wrapping_rem(GAZE_FRAMES);
                    }
                    StreamKind::IceChunks => {
                        ent.angles[2] = int_to_float(draw(rand, ROLLS));
                        ent.frame = draw(rand, ICE_FRAMES);
                    }
                }
                self.push_stream_entity(&mut count, ent);
                if kind == StreamKind::Sunstaff1 {
                    if !self.stream_room(count) {
                        return count;
                    }
                    let mut ent = StreamEntity::lit(second, org, Translucent::Yes);
                    ent.angles = [pitch, yaw, roll(FAST_ROLL_RATE)];
                    self.push_stream_entity(&mut count, ent);
                }
                for (o, u) in org.iter_mut().zip(unit) {
                    *o += u * STREAM_STEP;
                }
                d -= STREAM_STEP;
            }
            if matches!(kind, StreamKind::Sunstaff1 | StreamKind::Sunstaff2) {
                if f64::from(stream.last_trail_time) + TRAIL_WAIT < f64::from(time) {
                    stream.last_trail_time = time;
                    let dest = stream.dest;
                    h2.particles
                        .sunstaff_trail(rand, time, &mut stream.source, dest);
                }
                for (model, scale, translucent) in [
                    (end, END_SCALE, Translucent::No),
                    (flare, FLARE_SCALE, Translucent::Yes),
                ] {
                    if !self.stream_room(count) {
                        return count;
                    }
                    let mut ent = StreamEntity::lit(model, stream.dest, translucent);
                    ent.looks.scale = scale.wrapping_add(rand.rand() & SCALE_SPREAD_MASK);
                    self.push_stream_entity(&mut count, ent);
                }
            }
        }
        count
    }

    /// `NewStreamEntity`'s test: room in the visible list and fewer than 128 drawn.
    fn stream_room(&self, count: usize) -> bool {
        self.visedicts.len() < self.limits.visedicts && count < MAX_STREAM_ENTITIES
    }

    /// `NewStreamEntity`: `ent` joins the visible list.
    fn push_stream_entity(&mut self, count: &mut usize, ent: StreamEntity) {
        *count = count.saturating_add(1);
        let poses = self.effect_poses(ent.model, ent.frame);
        self.visedicts.push(SceneEntity {
            entity: EntitySlot::NONE,
            model: ent.model,
            origin: ent.origin,
            angles: ent.angles,
            frame: ent.frame,
            skin: ent.skin,
            poses,
            looks: Some(ent.looks),
            ..SceneEntity::default()
        });
    }
}
