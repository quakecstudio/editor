// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2001 James 'Ender' Brown [ender@quakesrc.org]
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_hlmdl.c, HL_CalculateBones, HL_CalcBoneAdj, HL_SetupBones, HLMDL_GetBoneData_Internal, QuaternionGLAngle, QuaternionGLMatrix
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/mathlib.c, QuaternionSlerp

//! Where the bones of a Half-Life model are (FTEMDL-14).

use core::f64::consts::PI;
use core::ops::Range;

use qs_units::Vec3;

use super::{Controller, HalfLifeBone, HalfLifeModel, PARTS, Sequence};
use crate::animated::{
    BoneMatrix, FrameState, MAX_BONES, MAX_CONTROLLERS, Region, Repeats, int_as_float, whole,
};
use crate::mdl::make::single;

/// The bit of an entity's `frame` that these models do not look at.
const NO_LERP: i32 = 0x8000;
/// `hlmdl_anim_t`: where the values of each part of a bone are, from the start of the record.
const TRACK: usize = 12;
/// The size of a value, and of an offset.
const SHORT: usize = 2;
/// A controller that turns all the way round.
const WRAPS: i32 = 0x8000;
/// The controllers that turn a bone, whose numbers are degrees.
const FIRST_TURN: i32 = 0x0008;
const LAST_TURN: i32 = 0x0020;
const HALF_TURN: f64 = 180.0;
const HALF: f64 = 0.5;
/// How far apart two turns are to be blended along the arc between them.
const APART: f64 = 0.000_000_01;
/// The kinds of blend that go two ways, and how many animations each way has.
const TWO_BY_TWO: i32 = 4;
const THREE_BY_THREE: i32 = 9;
const WAYS_OF_NINE: i32 = 3;

/// Where what moves the bones of a sequence is: a list of `hlmdl_anim_t`, one for each bone, for
/// each way of aiming.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Tracks {
    pub(super) file: usize,
    pub(super) at: usize,
}

/// A turn, as the four parts of a quaternion.
#[derive(Clone, Copy, Default)]
struct Turn([f32; 4]);

impl Turn {
    /// `QuaternionGLAngle`.
    fn from_angles(angles: Vec3) -> Self {
        let halves = angles.get().map(|angle| {
            let half = f64::from(single(f64::from(angle) * HALF));
            [single(half.sin()), single(half.cos())]
        });
        let [[sinr, cosr], [sinp, cosp], [siny, cosy]] = halves;
        Self([
            sinr * cosp * cosy - cosr * sinp * siny,
            cosr * sinp * cosy + sinr * cosp * siny,
            cosr * cosp * siny - sinr * sinp * cosy,
            cosr * cosp * cosy + sinr * sinp * siny,
        ])
    }

    fn dot(self, other: Self) -> f32 {
        let [a, b, c, d] = self.0;
        let [e, f, g, h] = other.0;
        a * e + b * f + c * g + d * h
    }

    /// Each part from the same part of both.
    fn mixed(self, other: Self, mix: impl Fn(f32, f32) -> f32) -> Self {
        let mut parts = self.0;
        for (part, other) in parts.iter_mut().zip(other.0) {
            *part = mix(*part, other);
        }
        Self(parts)
    }

    fn scaled(self, scale: f32) -> Self {
        Self(self.0.map(|part| part * scale))
    }

    /// `QuaternionSlerp`: along the shorter way round to `end`. Its last branch is for turns that
    /// are opposite, which none are when `end` has been turned to the shorter way.
    fn towards(self, end: Self, part: f32) -> Self {
        let apart = |sum: f32, part: f32| sum + part * part;
        let less = self.mixed(end, |a, b| a - b).0.into_iter().fold(0.0, apart);
        let more = self.mixed(end, |a, b| a + b).0.into_iter().fold(0.0, apart);
        let end = if less > more { end.scaled(-1.0) } else { end };
        let cosine = self.dot(end);
        let (from, to) = if 1.0 - f64::from(cosine) > APART {
            let angle = f64::from(single(f64::from(cosine).acos()));
            let sine = f64::from(single(angle.sin()));
            (
                single(((1.0 - f64::from(part)) * angle).sin() / sine),
                single((f64::from(part * single(angle))).sin() / sine),
            )
        } else {
            (1.0 - part, part)
        };
        self.mixed(end, |a, b| from * a + to * b)
    }

    /// `QuaternionGLMatrix`, for a bone at `place`.
    fn matrix(self, place: Vec3) -> BoneMatrix {
        let [x, y, z, w] = self.0;
        BoneMatrix::from_columns(
            [
                Vec3::new(
                    1.0 - 2.0 * y * y - 2.0 * z * z,
                    2.0 * x * y + 2.0 * w * z,
                    2.0 * x * z - 2.0 * w * y,
                ),
                Vec3::new(
                    2.0 * x * y - 2.0 * w * z,
                    1.0 - 2.0 * x * x - 2.0 * z * z,
                    2.0 * y * z + 2.0 * w * x,
                ),
                Vec3::new(
                    2.0 * x * z + 2.0 * w * y,
                    2.0 * y * z - 2.0 * w * x,
                    1.0 - 2.0 * x * x - 2.0 * y * y,
                ),
            ],
            place,
        )
    }
}

/// `QuaternionSlerp`: the turn between two, along the shorter way round.
#[must_use]
pub fn turn_between(from: [f32; 4], to: [f32; 4], part: f32) -> [f32; 4] {
    Turn(from).towards(Turn(to), part).0
}

/// The two poses that a time is between, and how far it is from the first to the second.
struct Between {
    from: i32,
    to: i32,
    part: f32,
}

impl Sequence {
    fn at(&self, time: f32) -> Option<Between> {
        if self.poses <= 0 {
            return None;
        }
        let place = (time * self.rate).max(0.0);
        let first = whole(place);
        let part = place - int_as_float(first);
        let within = |pose: i32| match self.repeats {
            _ if pose < self.poses => pose,
            Repeats::Loop => pose.checked_rem(self.poses).unwrap_or_default(),
            Repeats::Hold => self.poses.saturating_sub(1),
        };
        let (from, to) = (within(first), within(first.saturating_add(1)));
        Some(if to < from {
            Between {
                from: to,
                to: from,
                part: 1.0 - part,
            }
        } else {
            Between { from, to, part }
        })
    }

    /// How many animations it has each way that it may be aimed.
    const fn ways(&self) -> [i32; 2] {
        match self.blends {
            TWO_BY_TWO => [2, 2],
            THREE_BY_THREE => [WAYS_OF_NINE; 2],
            other => [other, 1],
        }
    }

    /// The animations that `aim` is between, and how much of each. A sequence with one way to aim
    /// has the two weights the other way round, as FTE has them.
    fn aimed(&self, aim: [f32; 2]) -> Vec<(i32, f32)> {
        let [across, up] = self.ways();
        let [x, y] = aim.map(|aim| ((aim + 1.0) / 2.0).clamp(0.0, 1.0));
        let near = |aim: f32, count: i32| {
            let last = count.saturating_sub(1);
            let place = int_as_float(last) * aim;
            let first = whole(place);
            let part = (place - int_as_float(first)).clamp(0.0, 1.0);
            (first, first.saturating_add(1).min(last), part)
        };
        let (left, right, x) = near(x, across);
        let mut blends = if up > 1 {
            let (low, high, y) = near(y, up);
            let of = |column: i32, row: i32| column.saturating_add(row.saturating_mul(across));
            vec![
                (of(right, high), x * y),
                (of(left, high), (1.0 - x) * y),
                (of(right, low), x * (1.0 - y)),
                (of(left, low), (1.0 - x) * (1.0 - y)),
            ]
        } else {
            vec![(left, x), (right, 1.0 - x)]
        };
        blends.retain(|(_, weight)| *weight != 0.0);
        blends
    }
}

impl Controller {
    /// `HL_CalcBoneAdj`: what it adds to a bone, from the entity's numbers.
    fn adjustment(&self, numbers: [f32; MAX_CONTROLLERS]) -> f32 {
        let number = numbers.get(self.number).copied().unwrap_or_default();
        let [least, most] = self.range;
        let value = if self.kind & WRAPS != 0 {
            number
        } else {
            let value = if number < least { least } else { number };
            if value > most { most } else { value }
        };
        if (FIRST_TURN..=LAST_TURN).contains(&self.kind) {
            single(PI * f64::from(value) / HALF_TURN)
        } else {
            value
        }
    }
}

impl HalfLifeModel {
    /// `HLMDL_GetBoneData_Internal`: every bone, told from its parent.
    pub(in crate::animated) fn relations(&self, state: &FrameState<'_>) -> Vec<BoneMatrix> {
        let adjustments: Vec<f32> = self
            .controllers
            .iter()
            .map(|controller| controller.adjustment(state.controllers))
            .collect();
        let count = self.bones.len();
        let split = usize::try_from(state.base_bones).unwrap_or_default();
        let split = split.min(count);
        let mut bones = self.region(&state.base, 0..split, &adjustments);
        bones.extend(self.region(&state.regular, split..MAX_BONES.min(count), &adjustments));
        bones
    }

    /// `HL_SetupBones`: the bones of a range.
    fn region(&self, region: &Region, bones: Range<usize>, adjustments: &[f32]) -> Vec<BoneMatrix> {
        let [shown, ..] = region.blends;
        let placed = self
            .sequence(shown.animation & !NO_LERP)
            .and_then(|sequence| {
                let between = sequence.at(shown.time)?;
                let tracks = sequence.tracks?;
                Some((sequence, between, tracks))
            });
        let Some((sequence, between, tracks)) = placed else {
            return vec![BoneMatrix::default(); bones.len()];
        };
        let aimed = if sequence.blends > 1 {
            sequence.aimed(region.aim)
        } else {
            Vec::new()
        };
        bones
            .filter_map(|n| {
                let bone = self.bones.get(n)?;
                let pose = |way: i32, pose: i32| {
                    let way = usize::try_from(way).unwrap_or_default();
                    let record = way.saturating_mul(self.bones.len()).saturating_add(n);
                    let at = tracks.at.saturating_add(record.saturating_mul(TRACK));
                    let file = self.files.get(tracks.file)?;
                    Some(bone.placed(file.get(at..)?, pose, adjustments))
                };
                Some(if aimed.is_empty() {
                    between.one(|at| pose(0, at).unwrap_or_default())
                } else {
                    between.several(&aimed, |way, at| pose(way, at).unwrap_or_default())
                })
            })
            .collect()
    }
}

impl Between {
    /// The bone between its places in the two poses.
    fn one(&self, pose: impl Fn(i32) -> BonePlace) -> BoneMatrix {
        let first = pose(self.from);
        let turn = Turn::from_angles(first.angles);
        if self.from == self.to {
            return turn.matrix(first.place);
        }
        let second = pose(self.to);
        let end = Turn::from_angles(second.angles);
        let place = first.place + (second.place - first.place) * self.part;
        turn.towards(end, self.part).matrix(place)
    }

    /// The bone between its places in the two poses of several animations. The turns are added up
    /// and made as long as a turn is.
    fn several(&self, ways: &[(i32, f32)], pose: impl Fn(i32, i32) -> BonePlace) -> BoneMatrix {
        let mut shares: Vec<(i32, i32, f32)> = Vec::new();
        if self.from == self.to {
            shares.extend(ways.iter().map(|(way, weight)| (*way, self.from, *weight)));
        } else {
            for (at, part) in [(self.from, 1.0 - self.part), (self.to, self.part)] {
                shares.extend(ways.iter().map(|(way, weight)| (*way, at, *weight * part)));
            }
        }
        let mut turn = Turn::default();
        let mut place = Vec3::default();
        for (n, (way, at, weight)) in shares.into_iter().enumerate() {
            let shown = pose(way, at);
            let more = Turn::from_angles(shown.angles);
            if n == 0 {
                (turn, place) = (more.scaled(weight), shown.place * weight);
                continue;
            }
            let signed = if more.dot(turn) < 0.0 {
                -weight
            } else {
                weight
            };
            turn = turn.mixed(more, |sum, part| sum + signed * part);
            place += shown.place * weight;
        }
        let length = single(f64::from(turn.dot(turn)).sqrt());
        if length != 0.0 {
            turn = turn.scaled(1.0 / length);
        }
        turn.matrix(place)
    }
}

/// Where a bone is, told from its parent.
#[derive(Clone, Copy, Default)]
struct BonePlace {
    place: Vec3,
    angles: Vec3,
}

impl HalfLifeBone {
    /// `HL_CalculateBones`: the bone in a pose. `track` starts at the bone's `hlmdl_anim_t`.
    fn placed(&self, track: &[u8], pose: i32, adjustments: &[f32]) -> BonePlace {
        let mut parts = self.values;
        for (n, part) in parts.iter_mut().enumerate() {
            let offset = qs_bytes::read_array(track, n.saturating_mul(SHORT));
            let offset = offset.map_or(0, u16::from_le_bytes);
            if offset != 0 {
                let values = track.get(usize::from(offset)..).unwrap_or_default();
                let scale = self.scales.get(n).copied().unwrap_or_default();
                *part += f32::from(value_at(values, pose)) * scale;
            }
            let controller = self.controllers.get(n).copied().unwrap_or(-1);
            let controller = usize::try_from(controller).ok();
            let adjustment = controller.and_then(|n| adjustments.get(n));
            *part += adjustment.copied().unwrap_or_default();
        }
        let [x, y, z, roll, pitch, yaw] = parts;
        debug_assert_eq!(parts.len(), PARTS, "a place and three angles");
        BonePlace {
            place: Vec3::new(x, y, z),
            angles: Vec3::new(roll, pitch, yaw),
        }
    }
}

/// `hlmdl_animvalue_t`: the value of a pose. The values are in runs: how many values a run has,
/// how many poses it is long, then the values. The last value stands for the poses that are left.
fn value_at(values: &[u8], pose: i32) -> i16 {
    let mut left = usize::try_from(pose).unwrap_or_default();
    let mut run = values;
    loop {
        let [own, length, ..] = *run else {
            return 0;
        };
        let (own, length) = (usize::from(own), usize::from(length));
        if length > left {
            let n = left.saturating_add(1).min(own);
            let value = qs_bytes::read_array(run, n.saturating_mul(SHORT));
            return value.map_or(0, i16::from_le_bytes);
        }
        left = left.saturating_sub(length);
        let size = own.saturating_add(1).saturating_mul(SHORT);
        run = run.get(size..).unwrap_or_default();
    }
}
