// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_ents.c, CompareAngles, CL_TransitionPacketEntities, CL_UpdateNetFrameLerpState, CL_LerpNetFrameState
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_skelobj.c, rag_lerpdeltaent

//! Where a client shows the server's entities between two of the server's messages (FTENET-9).

use std::collections::BTreeMap;

use qc_builtins::engine_state::Cvars;
use qc_edict::EdictNumber;
use qc_vm::convert::double_to_float;
use qs_mdl::animated::{Blend, BoneMatrix, BoneSpace, FrameState, Region, turn_between};
use qs_units::Vec3;

use super::deltas::SentEntities;
use super::sent::{FrameChange, SentBone, SentEntity, Shifted};
use super::setting_values::SettingValues;
use super::skeletons::Shown;
use crate::angle_vectors;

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
        const LONGEST: f32 = 0.3;
        const FARTHEST: f32 = 200.0;
        Self {
            longest: LONGEST,
            farthest: FARTHEST,
        }
    }
}

impl TrackSettings {
    /// The settings that `cvars` has, each of them as FTEQW starts with it when it is not there.
    #[must_use]
    pub fn of(cvars: &Cvars) -> Self {
        let otherwise = Self::default();
        let values = SettingValues(cvars);
        Self {
            longest: values.number("cl_lerp_maxinterval", otherwise.longest),
            farthest: values.number("cl_lerp_maxdistance", otherwise.farthest),
        }
    }
}

/// Whether an entity was there in the frame before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Seen {
    /// It has only come, or has gone somewhere else at once: it leaves no trail.
    #[default]
    New,
    Before,
}

/// `lerpents_t`: how an entity is moving.
#[derive(Clone, Debug, Default)]
pub struct Track {
    pub shifted: Shifted,
    /// Where it was shown the last time.
    pub last_origin: Vec3,
    pub seen: Seen,
    /// The bones of a skeleton that the server moves.
    pub bones: Vec<BoneMatrix>,
    from: Vec3,
    from_angles: [f32; 3],
    /// When it left `from`, and how long it takes.
    starts: f32,
    lasts: f32,
    /// The update that it is on its way for.
    update: u32,
}

/// `cl.lerpents`: how the server's entities are moving.
#[derive(Clone, Debug, Default)]
pub struct Tracks(BTreeMap<EdictNumber, Track>);

impl Tracks {
    #[must_use]
    pub fn get(&self, entity: EdictNumber) -> Option<&Track> {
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
    pub fn advance(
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
        for (number, sent) in entities {
            let old = before.entities.get(number);
            let old = old.filter(|_| self.0.contains_key(number));
            let track = self.0.entry(*number).or_default();
            let times = Times {
                before: before.time,
                now,
                longest: settings.longest,
            };
            track.last_origin = track.shifted.origin;
            let is_moved_on = old.is_none_or(|old| old.is_elsewhere(sent, settings.farthest));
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
            let force = if starts { Force::Starts } else { Force::GoesOn };
            track.show_frames(sent, force, &times);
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

impl SentEntity {
    /// Whether `next` is not where this one could have moved to.
    fn is_elsewhere(&self, next: &Self, farthest: f32) -> bool {
        let way = next.origin - self.origin;
        way.dot(way) > farthest * farthest
            || (next.movetype == 0 && facing(self.angles).dot(facing(next.angles)) < LARGEST_TURN)
            || next.model != self.model
            || (self.effects ^ next.effects) & TELEPORTS != 0
    }
}

/// The way that angles look.
fn facing(angles: [f32; 3]) -> Vec3 {
    let [pitch, yaw, _] = angles;
    angle_vectors([pitch, yaw, 0.0]).0
}

/// Angles between two, the shorter way round.
fn angles_between(from: [f32; 3], to: [f32; 3], part: f32) -> [f32; 3] {
    const TURN: f32 = 360.0;
    const HALF_TURN: f32 = 180.0;
    let mut angles = from;
    for (angle, to) in angles.iter_mut().zip(to) {
        if *angle - to > HALF_TURN {
            *angle -= TURN;
        }
        if *angle - to < -HALF_TURN {
            *angle += TURN;
        }
        *angle += part * (to - *angle);
    }
    angles
}

impl Track {
    fn start_anew(&mut self) {
        self.seen = Seen::New;
        self.last_origin = self.shifted.origin;
    }

    /// An entity that does not move, and shows the frame that it came with.
    pub(super) fn standing(sent: &SentEntity) -> Self {
        let mut track = Self::default();
        track.stand(sent);
        track.shifted.base_bone = sent.base_bone;
        for (change, frame) in [
            (&mut track.shifted.frame, sent.frame),
            (&mut track.shifted.base, sent.base_frame),
        ] {
            change.frame = frame;
            change.before = frame;
        }
        track
    }

    /// The entity is where the server has it.
    fn stand(&mut self, sent: &SentEntity) {
        self.shifted.origin = sent.origin;
        self.shifted.angles = sent.angles;
        self.shifted.next_origin = sent.origin;
        self.shifted.next_angles = sent.angles;
        self.from = sent.origin;
        self.from_angles = sent.angles;
    }

    fn move_on(&mut self, sent: &SentEntity, update: u32, times: &Times) {
        let shifted = &self.shifted;
        let steps = sent.render_flags & STEPS != 0;
        let goes = if steps {
            [shifted.next_origin, shifted.next_angles.into()] != [sent.origin, sent.angles.into()]
        } else {
            self.update != update
        };
        if goes {
            self.from = shifted.next_origin;
            self.from_angles = shifted.next_angles;
            self.shifted.next_origin = sent.origin;
            self.shifted.next_angles = sent.angles;
            let (starts, least) = if steps {
                (times.before, 0.0)
            } else {
                (times.now, SHORTEST_MOVE)
            };
            self.lasts = (starts - self.starts).min(times.longest).max(least);
            self.starts = starts;
        }
        let part = part_of(times.now - self.starts, self.lasts);
        let way = self.shifted.next_origin - self.from;
        self.shifted.origin = self.from + way * part;
        self.shifted.angles = angles_between(self.from_angles, self.shifted.next_angles, part);
    }

    /// `CL_UpdateNetFrameLerpState`. The base bones change by themselves when the entity says how
    /// many they are; all or none of them move as the whole model does.
    fn show_frames(&mut self, sent: &SentEntity, force: Force, times: &Times) {
        let (mut frame, mut base) = (sent.frame, sent.base_frame);
        if sent.base_bone != self.shifted.base_bone {
            match sent.base_bone {
                0 => base = frame,
                ALL_BASE => frame = base,
                _ => {}
            }
            self.shifted.base_bone = sent.base_bone;
        }
        self.shifted.base.change_to(base, force, times);
        self.shifted.frame.change_to(frame, force, times);
    }

    /// `rag_lerpdeltaent` (FTENET-9.6).
    fn show_bones(&mut self, old: Option<&SentEntity>, sent: &SentEntity, part: f32) {
        let old = old.filter(|old| old.bones.len() == sent.bones.len());
        let old = old.map_or(&sent.bones, |old| &old.bones);
        let bones = old.iter().zip(sent.bones.iter());
        self.bones = bones
            .map(|(old, new)| bone_between(old, new, part))
            .collect();
    }

    /// `CL_LerpNetFrameState`: what the entity shows of its model at `now` (FTENET-9.5).
    #[must_use]
    pub fn shown(&self, now: f32) -> Shown {
        let shifted = &self.shifted;
        let state = FrameState {
            base: shifted.base.region(now),
            base_bones: shifted.base_bone.into(),
            regular: shifted.frame.region(now),
            ..FrameState::default()
        };
        let bones = self.bones.clone();
        Shown::new(
            state,
            (!bones.is_empty()).then_some((bones, BoneSpace::Relative)),
        )
    }
}

/// How much of a time has passed, from 0 to 1. One that takes no time is over.
fn part_of(passed: f32, lasts: f32) -> f32 {
    if lasts > 0.0 {
        (passed / lasts).clamp(0.0, 1.0)
    } else {
        1.0
    }
}

/// Whether an animation starts again although its number is the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Force {
    Starts,
    GoesOn,
}

impl FrameChange {
    fn change_to(&mut self, frame: u16, force: Force, times: &Times) {
        if force == Force::GoesOn && frame == self.frame {
            return;
        }
        self.lasts = (times.now - self.since).clamp(0.0, times.longest);
        (self.before, self.before_since) = match force {
            Force::GoesOn => (self.frame, self.since),
            Force::Starts => (frame, times.now),
        };
        self.frame = frame;
        self.since = times.now;
    }

    fn region(&self, now: f32) -> Region {
        let part = part_of(now - self.since, self.lasts);
        let blend = |frame: u16, since: f32, weight: f32| Blend {
            animation: frame.into(),
            time: now - since,
            weight,
        };
        let mut region = Region::default();
        let [to, from, ..] = &mut region.blends;
        *to = blend(self.frame, self.since, part);
        *from = blend(self.before, self.before_since, 1.0 - part);
        region
    }
}

/// A bone between two that the server sent.
fn bone_between(old: &SentBone, new: &SentBone, part: f32) -> BoneMatrix {
    let ([from, turned_from], [to, turned_to]) = (split(old), split(new));
    let [x, y, z, _] = from;
    let from = Vec3::new(x, y, z);
    let [x, y, z, _] = to;
    let place = from + (Vec3::new(x, y, z) - from) * part;
    let turn = turn_between(turned_from, turned_to, part);
    BoneMatrix::turned(place, turn, Vec3::splat(1.0))
}

/// A bone's place, and its quaternion with the last part below 0.
fn split(bone: &SentBone) -> [[f32; 4]; 2] {
    const PLACE_SCALE: f64 = 1.0 / 64.0;
    const TURN_SCALE: f64 = 1.0 / 32767.0;
    let [x, y, z, qx, qy, qz, qw] = *bone;
    let sign = if qw > 0 { -TURN_SCALE } else { TURN_SCALE };
    let scaled = |part: i16, scale: f64| double_to_float(f64::from(part) * scale);
    [
        [x, y, z, 0].map(|part| scaled(part, PLACE_SCALE)),
        [qx, qy, qz, qw].map(|part| scaled(part, sign)),
    ]
}

#[cfg(test)]
mod tests;
