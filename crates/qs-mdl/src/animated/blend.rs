// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/com_mesh.c, Alias_BuildSkelLerps, Alias_FindRawSkelData, Alias_BlendBoneData, Alias_GetBoneInformation

//! Which poses of a model an entity shows, and how much of each (FTEMDL-2).

use core::ops::Range;

use super::bones::{BoneMatrix, BoneSpace, MAX_BONES, Pose};
use super::{AliasModel, Animation, Repeats};

/// `FRAME_BLENDS`: how many animations a part of a model blends.
pub const FRAME_BLENDS: usize = 4;
/// `MAX_BONE_CONTROLLERS`: how many numbers turn the bones of a Half-Life model.
pub const MAX_CONTROLLERS: usize = 5;

/// One animation, how long it has run, and how much of it shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Blend {
    /// Which animation: a number that is none of the model's shows the first.
    pub animation: i32,
    pub time: f32,
    pub weight: f32,
}

/// What a part of a model shows, `framestateregion_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Region {
    pub blends: [Blend; FRAME_BLENDS],
    /// Where a Half-Life animation is between the ways it may be aimed.
    pub aim: [f32; 2],
}

/// Bones that a program placed itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedBones<'a> {
    pub bones: &'a [BoneMatrix],
    pub space: BoneSpace,
}

/// What an entity shows of its model, `framestate_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameState<'a> {
    /// What the bones before `base_bones` show, `FST_BASE`.
    pub base: Region,
    /// How many bones that is.
    pub base_bones: i32,
    /// What the other bones show, `FS_REG`.
    pub regular: Region,
    pub controllers: [f32; MAX_CONTROLLERS],
    /// What is shown in place of any animation.
    pub placed: Option<PlacedBones<'a>>,
}

/// One pose and how much of it shows.
#[derive(Clone, Copy, Debug)]
struct Share<'a> {
    weight: f32,
    pose: &'a [BoneMatrix],
}

/// Bones that follow each other and show the same poses, `skellerps_t`.
#[derive(Clone, Debug)]
pub(super) struct BoneRun<'a> {
    pub(super) bones: Range<usize>,
    pub(super) space: BoneSpace,
    shares: Vec<Share<'a>>,
}

impl BoneRun<'_> {
    /// The matrix of one bone, from every pose.
    pub(super) fn matrix(&self, bone: usize) -> BoneMatrix {
        let of = |share: &Share<'_>| {
            let matrix = share.pose.get(bone).copied().unwrap_or_default();
            matrix.weighed(share.weight)
        };
        let mut shares = self.shares.iter();
        let first = shares.next().map_or_default(of);
        shares.fold(first, |sum, share| sum.plus(&of(share)))
    }
}

impl Animation {
    /// The two poses that `time` is between, and how far it is from the first to the second.
    fn poses_at(&self, time: f32) -> Option<(usize, usize, f32)> {
        let count = i64::try_from(self.poses.len()).ok().filter(|n| *n > 0)?;
        let place = time * self.rate;
        let floor = place.floor();
        let whole = |pose: i64| {
            let pose = match self.repeats {
                Repeats::Loop => pose.rem_euclid(count),
                Repeats::Hold => pose.clamp(0, count.saturating_sub(1)),
            };
            usize::try_from(pose).unwrap_or_default()
        };
        let first = i64::from(super::whole(floor));
        let (from, to) = (whole(first), whole(first.saturating_add(1)));
        let between = if from == to { 0.0 } else { place - floor };
        Some((from, to, between))
    }
}

impl AliasModel {
    /// `Alias_BuildSkelLerps`: the poses that one region blends, `None` when none shows.
    fn shares(&self, region: &Region) -> Option<(BoneSpace, Vec<Share<'_>>)> {
        let mut space = None;
        let mut shares: Vec<Share<'_>> = Vec::new();
        let (mut total, mut dropped) = (0.0_f32, 0.0_f32);
        for blend in region.blends {
            if blend.weight == 0.0 {
                continue;
            }
            let animation = usize::try_from(blend.animation)
                .ok()
                .and_then(|n| self.animations.get(n))
                .or_else(|| self.animations.first());
            let known = animation
                .filter(|animation| *space.get_or_insert(animation.space) == animation.space)
                .and_then(|animation| Some((animation, animation.poses_at(blend.time)?)));
            let Some((animation, (from, to, between))) = known else {
                dropped += blend.weight;
                continue;
            };
            for (pose, part) in [(from, 1.0 - between), (to, between)] {
                let weight = part * blend.weight;
                if weight > 0.0 {
                    total += weight;
                    shares.push(Share {
                        weight,
                        pose: self.pose_of(animation, pose),
                    });
                }
            }
        }
        if total != 0.0 && dropped != 0.0 {
            let scale = (total + dropped) / total;
            for share in &mut shares {
                share.weight *= scale;
            }
        }
        (!shares.is_empty()).then(|| (space.unwrap_or_default(), shares))
    }

    /// `Alias_FindRawSkelData`: what the bones of a range show.
    pub(super) fn bone_runs(
        &self,
        state: &FrameState<'_>,
        range: Range<usize>,
    ) -> Vec<BoneRun<'_>> {
        let last = range.end.min(self.skeleton.0.len());
        let split = usize::try_from(state.base_bones).unwrap_or(MAX_BONES);
        let mut runs = Vec::new();
        for (region, bones) in [(&state.base, 0..split), (&state.regular, split..MAX_BONES)] {
            let bones = bones.start.max(range.start)..bones.end.min(last);
            if bones.is_empty() {
                continue;
            }
            let shown = self.shares(region).or_else(|| {
                let base = Share {
                    weight: 1.0,
                    pose: self.base.as_deref()?,
                };
                Some((BoneSpace::Absolute, vec![base]))
            });
            if let Some((space, shares)) = shown {
                runs.push(BoneRun {
                    bones,
                    space,
                    shares,
                });
            }
        }
        runs
    }

    /// `Alias_BlendBoneData`: each bone of a range that shows a pose told from its parent, and its
    /// matrix. What a program placed is not looked at.
    pub(super) fn blended(
        &self,
        state: &FrameState<'_>,
        range: Range<usize>,
    ) -> Vec<(usize, BoneMatrix)> {
        self.bone_runs(state, range)
            .iter()
            .filter(|run| run.space == BoneSpace::Relative)
            .flat_map(|run| run.bones.clone().map(|bone| (bone, run.matrix(bone))))
            .collect()
    }

    /// `Alias_GetBoneInformation`: what moves every vertex of the base pose to where an entity
    /// shows it.
    #[must_use]
    pub fn skinning(&self, state: &FrameState<'_>) -> Pose {
        let count = self.skeleton.0.len();
        if let Some(placed) = state.placed.filter(|placed| placed.bones.len() >= count) {
            return self.skeleton.skinning(placed.bones, placed.space);
        }
        let runs = self.bone_runs(state, 0..count);
        let space = runs.first().map_or_default(|run| run.space);
        let mut pose = vec![BoneMatrix::IDENTITY; count];
        for run in &runs {
            for (bone, place) in run
                .bones
                .clone()
                .zip(pose.get_mut(run.bones.clone()).into_iter().flatten())
            {
                *place = run.matrix(bone);
            }
        }
        self.skeleton.skinning(&pose, space)
    }
}
