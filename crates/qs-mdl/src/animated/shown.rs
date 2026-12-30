// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2001 James 'Ender' Brown [ender@quakesrc.org]
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/com_mesh.c, Alias_TransformVerticies_V, Mod_Trace
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_hlmdl.c, HLMDL_Trace

//! Where the parts of a model are as an entity shows it, for what may hit them (FTEBI-46).

use qs_units::Vec3;

use super::{
    AliasModel, BoneMatrix, BoneSpace, BoneVertex, FrameState, HalfLifeModel, Pose, Surface,
    Vertices, whole,
};

impl BoneVertex {
    /// `Alias_TransformVerticies_V`: where the vertex is when the bones are as in `skinning`. One
    /// that only its first bone pulls is pulled all the way.
    fn moved(&self, skinning: &[BoneMatrix]) -> Vec3 {
        let matrix = |bone: usize| skinning.get(bone).copied().unwrap_or_default();
        let [first, ..] = self.bones;
        let [weight, second, ..] = self.weights;
        let all = if second == 0.0 {
            matrix(first)
        } else {
            let others = self.bones.into_iter().zip(self.weights).skip(1);
            others
                .take_while(|(_, weight)| *weight != 0.0)
                .fold(matrix(first).weighed(weight), |sum, (bone, weight)| {
                    sum.plus(&matrix(bone).weighed(weight))
                })
        };
        all.moved(self.vertex.place)
    }
}

impl AliasModel {
    /// Where the vertices of a surface are, told from the model; none when it has no such pose. A
    /// surface that no bones move shows one pose of the animation, without any between two. Without
    /// a `state` it is the first pose, and what bones move is in the base pose.
    #[must_use]
    pub fn places_shown(
        &self,
        surface: &Surface,
        state: Option<&FrameState<'_>>,
    ) -> Option<Vec<Vec3>> {
        match &surface.vertices {
            Vertices::OnBones(vertices) => {
                let state = state.filter(|_| !self.skeleton.0.is_empty());
                let Some(state) = state else {
                    return Some(vertices.iter().map(|vertex| vertex.vertex.place).collect());
                };
                let skinning = self.skinning(state);
                let moved = vertices.iter().map(|vertex| vertex.moved(&skinning));
                Some(moved.collect())
            }
            Vertices::Posed(poses) => {
                let [shown, ..] = state.copied().unwrap_or_default().regular.blends;
                let animation = usize::try_from(shown.animation).unwrap_or(0);
                let animation = animation.checked_rem(self.animations.len())?;
                let animation = self.animations.get(animation)?;
                let pose = usize::try_from(whole(shown.time * animation.rate)).unwrap_or(0);
                let pose = pose.checked_rem(animation.poses.len())?;
                let vertices = poses.get(*animation.poses.get(pose)?)?;
                Some(vertices.iter().map(|vertex| vertex.place).collect())
            }
        }
    }
}

impl HalfLifeModel {
    /// Where the bones are for something that is turned as `turn`.
    #[must_use]
    pub fn bones_shown(&self, state: &FrameState<'_>, turn: &BoneMatrix) -> Pose {
        let (bones, space) = match state.placed {
            Some(placed) => (placed.bones.to_vec(), placed.space),
            None => (self.relations(state), BoneSpace::Relative),
        };
        let mut shown = Pose::with_capacity(bones.len());
        for (bone, known) in bones.iter().zip(&self.bones) {
            let parent = match space {
                BoneSpace::Relative => known.parent.and_then(|parent| shown.get(parent)),
                BoneSpace::Absolute => None,
            };
            shown.push(parent.unwrap_or(turn).times(bone));
        }
        shown
    }
}
