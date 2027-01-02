// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_ents.c, CompareAngles, CL_TransitionPacketEntities, CL_UpdateNetFrameLerpState, CL_LerpNetFrameState
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_skelobj.c, rag_lerpdeltaent

//! Where a client shows the server's entities between two of the server's messages (FTENET-9).

use std::collections::BTreeMap;

use qc_edict::EdictNumber;
use qc_vm::convert::double_to_float;
use qs_mdl::animated::{BoneMatrix, turn_between};
use qs_sim::angle_vectors;
use qs_sim::protocol::fteqw::{BoneState, EntityState};
use qs_units::Vec3;

use super::entities::SentEntities;
use crate::entity::{AnimationLerp, CL_LERP_MAXINTERVAL, LerpSettings, Started};
use crate::models::ModelInfo;
use crate::scene::{Animation, PoseBlend};
use crate::view::{FULL_TURN, HALF_TURN};

/// `RENDER_STEP`: an entity that moves only now and then, as monsters do.
const STEPS: u8 = 1;
/// `EF_RESTARTANIM_BIT` and `EF_TELEPORT_BIT`: each change of one starts the animation again, or
/// has the entity go straight to its new place.
const RESTARTS: u32 = 1 << 20;
const TELEPORTS: u32 = 1 << 21;
/// The cosine of the largest turn that is still shown as a turn.
const LARGEST_TURN: f32 = 0.707;
/// The least time that a move takes.
const SHORTEST_MOVE: f32 = 0.001;
/// Bones of a model all move with its own animation, `basebone`.
const ALL_BASE: u8 = u8::MAX;

/// How the client shows what is between two messages.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackSettings {
    /// `cl_lerp_maxinterval`: no move and no change of a frame is shown over more seconds.
    pub longest: f32,
    /// `cl_lerp_maxdistance`: an entity that has gone farther is at its new place at once.
    pub farthest: f32,
}

impl Default for TrackSettings {
    fn default() -> Self {
        const FARTHEST: f32 = 200.0;
        Self {
            longest: CL_LERP_MAXINTERVAL,
            farthest: FARTHEST,
        }
    }
}

impl TrackSettings {
    /// The settings that `number` gives by name, FTE's own for one that it lacks.
    pub(super) fn read(number: impl Fn(&str) -> Option<f32>) -> Self {
        let usual = Self::default();
        Self {
            longest: number("cl_lerp_maxinterval").unwrap_or(usual.longest),
            farthest: number("cl_lerp_maxdistance").unwrap_or(usual.farthest),
        }
    }
}

/// Whether an entity was there in the frame before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Seen {
    /// It has only come, or has gone somewhere else at once: it leaves no trail.
    #[default]
    New,
    Before,
}

/// `lerpents_t`: how an entity is moving.
#[derive(Clone, Debug, Default)]
pub(super) struct Track {
    /// Where it is shown.
    pub(super) origin: Vec3,
    pub(super) angles: [f32; 3],
    /// Where it was shown the last time.
    pub(super) last_origin: Vec3,
    pub(super) seen: Seen,
    /// Its animation, and that of the bones before `base_bone`.
    frame: AnimationLerp,
    base: AnimationLerp,
    base_bone: u8,
    /// The bones of a skeleton that the server moves.
    bones: Vec<BoneMatrix>,
    /// The move that it makes.
    from: Vec3,
    from_angles: [f32; 3],
    to: Vec3,
    to_angles: [f32; 3],
    /// When it left `from`, and how long it takes.
    starts: f32,
    lasts: f32,
    /// The update that it is on its way for.
    update: u32,
}

/// `cl.lerpents`: how the server's entities are moving.
#[derive(Clone, Debug, Default)]
pub(super) struct Tracks(BTreeMap<EdictNumber, Track>);

impl Tracks {
    pub(super) fn get(&self, entity: EdictNumber) -> Option<&Track> {
        self.0.get(&entity)
    }

    /// The trail of an entity goes on from where it is now.
    pub(super) fn see(&mut self, entity: EdictNumber) {
        if let Some(track) = self.0.get_mut(&entity) {
            track.seen = Seen::Before;
        }
    }

    /// `CL_TransitionPacketEntities`: every entity of `latest` is shown as at `now`, by the
    /// server's clock (FTENET-9.1 to FTENET-9.5).
    pub(super) fn advance(
        &mut self,
        [before, latest]: [&SentEntities; 2],
        now: f32,
        settings: TrackSettings,
    ) {
        let entities = &latest.entities;
        self.0.retain(|entity, _| entities.contains_key(entity));
        // With no message after `now`, the latest one stands for both.
        let before = if latest.time < now { latest } else { before };
        let part = if latest.time > before.time {
            (now - before.time) / (latest.time - before.time)
        } else {
            1.0
        };
        let times = Times {
            before: before.time,
            now,
            longest: settings.longest,
        };
        for (number, sent) in entities {
            let old = before.entities.get(number);
            let old = old.filter(|_| self.0.contains_key(number));
            let track = self.0.entry(*number).or_default();
            track.last_origin = track.origin;
            let is_moved_on = old.is_none_or(|old| !could_reach(old, sent, settings.farthest));
            if sent.movetype != 0 {
                track.stand(sent);
                if old.is_none() {
                    track.start_anew();
                }
            } else if is_moved_on {
                track.stand(sent);
                track.lasts = latest.time - before.time;
                track.starts = before.time;
                track.start_anew();
            } else {
                track.move_on(sent, latest.update_of(*number), &times);
            }
            track.update = latest.update_of(*number);
            let restarts = old.is_none_or(|old| (old.effects ^ sent.effects) & RESTARTS != 0);
            let starts = if sent.movetype != 0 {
                old.is_none()
            } else {
                is_moved_on || restarts
            };
            let change = if starts {
                Change::Anew
            } else {
                Change::IfOther
            };
            track.show_frames(sent, change, &times);
            track.show_bones(old, sent, part);
        }
    }
}

/// When a frame is, and the message before it.
struct Times {
    before: f32,
    now: f32,
    longest: f32,
}

/// Whether `old` could have moved to where `new` is.
fn could_reach(old: &EntityState, new: &EntityState, farthest: f32) -> bool {
    let way = new.origin - old.origin;
    way.dot(way) <= farthest * farthest
        && (new.movetype != 0 || facing(old.angles).dot(facing(new.angles)) >= LARGEST_TURN)
        && new.model == old.model
        && (old.effects ^ new.effects) & TELEPORTS == 0
}

/// The way that angles look.
fn facing([pitch, yaw, _]: [f32; 3]) -> Vec3 {
    angle_vectors([pitch, yaw, 0.0]).0
}

/// Angles between two, the shorter way round.
fn angles_between(from: [f32; 3], to: [f32; 3], part: f32) -> [f32; 3] {
    let mut angles = from;
    for (angle, to) in angles.iter_mut().zip(to) {
        if *angle - to > HALF_TURN {
            *angle -= FULL_TURN;
        }
        if *angle - to < -HALF_TURN {
            *angle += FULL_TURN;
        }
        *angle += part * (to - *angle);
    }
    angles
}

impl Track {
    const fn start_anew(&mut self) {
        self.seen = Seen::New;
        self.last_origin = self.origin;
    }

    /// An entity that does not move, and shows the frame that it came with.
    pub(super) fn standing(sent: &EntityState) -> Self {
        let started = |frame: u16| {
            AnimationLerp::standing(Started {
                frame: frame.into(),
                at: 0.0,
            })
        };
        let mut track = Self {
            frame: started(sent.frame),
            base: started(sent.base_frame),
            base_bone: sent.base_bone,
            ..Self::default()
        };
        track.stand(sent);
        track
    }

    /// The entity is where the server has it.
    const fn stand(&mut self, sent: &EntityState) {
        self.origin = sent.origin;
        self.angles = sent.angles;
        self.to = sent.origin;
        self.to_angles = sent.angles;
        self.from = sent.origin;
        self.from_angles = sent.angles;
    }

    fn move_on(&mut self, sent: &EntityState, update: u32, times: &Times) {
        let steps = sent.render_flags & STEPS != 0;
        let goes = if steps {
            [self.to, self.to_angles.into()] != [sent.origin, sent.angles.into()]
        } else {
            self.update != update
        };
        if goes {
            self.from = self.to;
            self.from_angles = self.to_angles;
            self.to = sent.origin;
            self.to_angles = sent.angles;
            let (starts, least) = if steps {
                (times.before, 0.0)
            } else {
                (times.now, SHORTEST_MOVE)
            };
            self.lasts = (starts - self.starts).min(times.longest).max(least);
            self.starts = starts;
        }
        let part = if self.lasts > 0.0 {
            ((times.now - self.starts) / self.lasts).clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.origin = self.from + (self.to - self.from) * part;
        self.angles = angles_between(self.from_angles, self.to_angles, part);
    }

    /// `CL_UpdateNetFrameLerpState`. The base bones change by themselves when the entity says how
    /// many they are; all or none of them move as the whole model does.
    fn show_frames(&mut self, sent: &EntityState, change: Change, times: &Times) {
        let (mut frame, mut base) = (sent.frame, sent.base_frame);
        if sent.base_bone != self.base_bone {
            match sent.base_bone {
                0 => base = frame,
                ALL_BASE => frame = base,
                _ => {}
            }
            self.base_bone = sent.base_bone;
        }
        for (shown, frame) in [(&mut self.base, base), (&mut self.frame, frame)] {
            let started = Started {
                frame: frame.into(),
                at: times.now,
            };
            match change {
                Change::Anew => *shown = AnimationLerp::standing(started),
                Change::IfOther if started.frame == shown.new.frame => {}
                Change::IfOther => {
                    shown.change_to(started, times.now - shown.new.at, times.longest)
                }
            }
        }
    }

    /// `rag_lerpdeltaent` (FTENET-9.6).
    fn show_bones(&mut self, old: Option<&EntityState>, sent: &EntityState, part: f32) {
        let old = old.filter(|old| old.bones.len() == sent.bones.len());
        let old = old.map_or(&sent.bones, |old| &old.bones);
        let bones = old.iter().zip(sent.bones.iter());
        self.bones = bones
            .map(|(old, new)| bone_between(*old, *new, part))
            .collect();
    }

    /// `CL_LerpNetFrameState`: what the entity shows of a model with bones at `time`
    /// (FTENET-9.5).
    pub(super) fn animation(&self, time: f32, lerp: LerpSettings) -> Animation {
        Animation {
            base: self.base.region(time, lerp),
            base_bones: self.base_bone,
            regular: self.frame.region(time, lerp),
            bones: self.bones.clone(),
        }
    }

    /// What the entity shows of an alias model at `time` (FTENET-9.5).
    pub(super) fn poses(&self, model: &ModelInfo, time: f32, lerp: LerpSettings) -> PoseBlend {
        self.frame.poses(model, time, lerp)
    }
}

/// When an animation starts again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    /// Although its number may be the same.
    Anew,
    IfOther,
}

/// A bone between two that the server sent.
fn bone_between(old: BoneState, new: BoneState, part: f32) -> BoneMatrix {
    let ([from, turned_from], [to, turned_to]) = (split(old), split(new));
    let [x, y, z, _] = from;
    let from = Vec3::new(x, y, z);
    let [x, y, z, _] = to;
    let place = from + (Vec3::new(x, y, z) - from) * part;
    let turn = turn_between(turned_from, turned_to, part);
    BoneMatrix::turned(place, turn, Vec3::splat(1.0))
}

/// A bone's place, and its quaternion with the last part below 0.
fn split([x, y, z, qx, qy, qz, qw]: BoneState) -> [[f32; 4]; 2] {
    const PLACE_SCALE: f64 = 1.0 / 64.0;
    const TURN_SCALE: f64 = 1.0 / 32767.0;
    let sign = if qw > 0 { -TURN_SCALE } else { TURN_SCALE };
    let scaled = |part: i16, scale: f64| double_to_float(f64::from(part) * scale);
    [
        [x, y, z, 0].map(|part| scaled(part, PLACE_SCALE)),
        [qx, qy, qz, qw].map(|part| scaled(part, sign)),
    ]
}

#[cfg(test)]
mod tests;
