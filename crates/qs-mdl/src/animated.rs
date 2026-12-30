// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/com_mesh.c, Mod_GetNumBones, Mod_GetBoneRelations, Mod_GetBoneParent, Mod_GetBoneName, Mod_GetTag, Mod_TagNumForName, Mod_FrameNumForName, Mod_FrameNumForAction, Mod_GetModelEvent, Mod_FrameNameForNum, Mod_FrameInfoForNum, Mod_GetFrameDuration, Mod_DefaultMesh, Alias_BuildGPUWeights
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_model.c, Mod_LoadModelWorker

//! Models as FTEQW keeps them, whatever format their files have (`docs/spec/fte-models.md`).
//!
//! FTE turns almost every format into one kind of model ([`AliasModel`]): surfaces, bones,
//! animations made of poses, and events. A Half-Life model ([`HalfLifeModel`]) stays as its file
//! has it, because its bones are worked out each time they are asked for. [`AnimatedModel`] is
//! either.

pub mod blend;
pub mod bones;
mod darkplaces;
mod halflife;
mod iqm;
mod kingpin;
mod md3;
mod md5;
mod messages;
mod obj;
mod psk;
mod quake;
mod quake2;
mod reading;
mod shown;
mod side_files;
#[cfg(test)]
mod tests;
mod zymotic;

use core::cmp::Ordering;

use qs_units::{Bounds, Vec3};

pub use blend::{Blend, FRAME_BLENDS, FrameState, MAX_CONTROLLERS, PlacedBones, Region};
pub use bones::{Bone, BoneMatrix, BoneSpace, MAX_BONES, Pose, Skeleton};
pub use halflife::{
    Attachment, HalfLifeBone, HalfLifeMesh, HalfLifeModel, HalfLifeTexture, Hitbox, Sequence,
    TextureFlags, turn_between,
};
pub use messages::{Message, ModelError};

use crate::mdl::make::single;

/// `FTECONTENTS_BODY`: what a surface is made of when its file does not say.
pub const CONTENTS_BODY: u32 = 0x0200_0000;
/// How many bytes a name of a model's keeps, `char name[64]` without its 0.
const LONGEST_NAME: usize = 63;
/// The longest name that a move is told of, `char name[16]` without its end.
const LONGEST_STRUCK_NAME: usize = 15;
/// How many bones pull one vertex.
pub const PULLS: usize = 4;
/// The corners of a triangle.
const CORNERS: usize = 3;

/// Where a vertex is and which way it faces.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub place: Vec3,
    pub normal: Vec3,
}

/// A vertex of the base pose that bones move.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BoneVertex {
    pub vertex: Vertex,
    pub bones: [usize; PULLS],
    pub weights: [f32; PULLS],
}

/// Where a surface's vertices are.
#[derive(Clone, Debug, PartialEq)]
pub enum Vertices {
    /// In each pose of the model.
    Posed(Vec<Vec<Vertex>>),
    /// In the base pose, moved by the bones.
    OnBones(Vec<BoneVertex>),
}

impl Default for Vertices {
    fn default() -> Self {
        Self::Posed(Vec::new())
    }
}

/// One picture of a skin that changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkinFrame {
    /// The name of its shader or picture.
    pub shader: Vec<u8>,
    /// What the shader is when nothing else says.
    pub script: Vec<u8>,
}

/// A skin of a surface.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skin {
    pub name: Vec<u8>,
    pub frames: Vec<SkinFrame>,
    /// Pictures in a second.
    pub speed: f32,
}

/// `surfaceid`: what a program is told of the surface that a trace hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceId(u32);

impl SurfaceId {
    /// The number of a surface whose file has none: its place in the model, from 1 on.
    fn of_place(index: usize) -> Self {
        Self(u32::try_from(index).unwrap_or_default().saturating_add(1))
    }

    #[must_use]
    pub const fn number(self) -> u32 {
        self.0
    }
}

/// One part of a model that is drawn at once, `galiasinfo_t`.
#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    pub name: Vec<u8>,
    /// The name that a move which meets it is told of, `csurface.name`: a shorter one.
    pub struck_name: Vec<u8>,
    /// What it is made of.
    pub contents: u32,
    pub flags: u32,
    /// What a trace that hits it says it hit.
    pub id: SurfaceId,
    /// The set of surfaces it is one of, of which one shows. `None` always shows.
    pub set: Option<u16>,
    /// Which of its set it is.
    pub choice: u32,
    /// How far away it is seen from, and how far away it is not seen any more.
    pub distances: [f32; 2],
    pub triangles: Vec<[usize; CORNERS]>,
    pub vertices: Vertices,
    pub texture_places: Vec<[f32; 2]>,
    /// Red, green, blue and how solid, for the formats that have colours.
    pub colours: Vec<[f32; 4]>,
    pub skins: Vec<Skin>,
}

impl Skin {
    /// A skin of one picture, which has `speed` in a second.
    fn of_shader(name: &[u8], speed: f32) -> Self {
        Self {
            name: Vec::new(),
            frames: vec![SkinFrame {
                shader: shortened(name),
                script: Vec::new(),
            }],
            speed,
        }
    }
}

impl Surface {
    /// `Mod_DefaultMesh`: an empty surface, the `index`th of its model.
    fn new(name: &[u8], index: usize) -> Self {
        let name = shortened(name);
        let after_path = name
            .rsplit(|byte| matches!(byte, b'/' | b'\\'))
            .next()
            .unwrap_or_default();
        let kept = after_path.len().min(LONGEST_STRUCK_NAME);
        Self {
            struck_name: after_path.get(..kept).unwrap_or_default().to_vec(),
            name,
            contents: CONTENTS_BODY,
            flags: 0,
            id: SurfaceId::of_place(index),
            set: None,
            choice: 0,
            distances: [0.0; 2],
            triangles: Vec::new(),
            vertices: Vertices::default(),
            texture_places: Vec::new(),
            colours: Vec::new(),
            skins: Vec::new(),
        }
    }

    /// Where its vertices are, in every pose or in the base pose.
    fn places(&self) -> Vec<Vec3> {
        match &self.vertices {
            Vertices::Posed(poses) => poses.iter().flatten().map(|vertex| vertex.place).collect(),
            Vertices::OnBones(vertices) => {
                vertices.iter().map(|vertex| vertex.vertex.place).collect()
            }
        }
    }

    /// `Mod_AccumulateTextureVectors` and `Mod_NormaliseTextureVectors`: the normals of surfaces
    /// that share their vertices, from the triangles that each vertex is a corner of.
    fn smooth(surfaces: &mut [Self]) {
        let Some(Vertices::OnBones(vertices)) = surfaces.first().map(|first| &first.vertices)
        else {
            return;
        };
        let place = |n: usize| vertices.get(n).map(|vertex| vertex.vertex.place);
        let mut normals = vec![Vec3::default(); vertices.len()];
        for triangle in surfaces.iter().flat_map(|surface| &surface.triangles) {
            let [Some(a), Some(b), Some(c)] = triangle.map(place) else {
                continue;
            };
            let normal = (c - a).cross(b - a);
            for corner in triangle {
                if let Some(sum) = normals.get_mut(*corner) {
                    *sum += normal;
                }
            }
        }
        for surface in surfaces {
            if let Vertices::OnBones(vertices) = &mut surface.vertices {
                for (vertex, normal) in vertices.iter_mut().zip(&normals) {
                    let (normal, _) = (vertex.vertex.normal + *normal).normalize();
                    vertex.vertex.normal = normal;
                }
            }
        }
    }
}

/// Something that happens at a time of an animation, such as a step's sound.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelEvent {
    pub time: f32,
    pub code: i32,
    pub data: Vec<u8>,
}

/// What an animation does after its last pose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeats {
    Loop,
    #[default]
    Hold,
}

impl From<bool> for Repeats {
    fn from(is_looped: bool) -> Self {
        if is_looped { Self::Loop } else { Self::Hold }
    }
}

/// An animation, which QuakeC calls a frame, `galiasanimation_t`.
#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    pub name: Vec<u8>,
    /// What its bones' matrices are told from.
    pub space: BoneSpace,
    /// Its poses, by their numbers in the model.
    pub poses: Vec<usize>,
    pub repeats: Repeats,
    /// Poses in a second.
    pub rate: f32,
    /// What a program asks for it as, -1 for nothing.
    pub action: i32,
    /// How often it is chosen of those with the same action.
    pub action_weight: f32,
    /// In the order they happen.
    pub events: Vec<ModelEvent>,
}

impl Default for Animation {
    fn default() -> Self {
        Self {
            name: Vec::new(),
            space: BoneSpace::Relative,
            poses: Vec::new(),
            repeats: Repeats::Hold,
            rate: 0.0,
            action: -1,
            action_weight: 0.0,
            events: Vec::new(),
        }
    }
}

impl Animation {
    /// How long it is: every pose lasts as long.
    fn duration(&self) -> f32 {
        count_as_float(self.poses.len()) / self.rate
    }

    /// Adds an event after those that happen no later.
    fn add_event(&mut self, event: ModelEvent) {
        let at = self.events.iter().position(|other| {
            let order = other.time.partial_cmp(&event.time);
            order.is_none_or(Ordering::is_gt)
        });
        self.events.insert(at.unwrap_or(self.events.len()), event);
    }
}

/// A place of an MD3 model that other models are held at, `md3tag_t`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tag {
    pub name: Vec<u8>,
    /// Where it is in each frame.
    pub frames: Vec<BoneMatrix>,
}

/// Whether anything can move a model's vertices, the `isstatic` of `Mod_SetMeshModelFuncs`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Build {
    #[default]
    Moving,
    /// A Wavefront model, or an IQM one that no bones pull. It can stand as a part of the map.
    Fixed,
}

/// A model of any format but Half-Life's, a list of `galiasinfo_t`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AliasModel {
    pub surfaces: Vec<Surface>,
    pub skeleton: Skeleton,
    /// Where the bones are in each pose, for a model that has bones.
    pub poses: Vec<Pose>,
    pub animations: Vec<Animation>,
    /// Where the bones are when nothing moves them, told from the model.
    pub base: Option<Pose>,
    pub tags: Vec<Tag>,
    /// Such as `EF_ROCKET`: what a model leaves behind it.
    pub flags: u32,
    pub bounds: Bounds,
    pub build: Build,
}

impl Vertices {
    /// How many poses it has places for.
    const fn pose_count(&self) -> usize {
        match self {
            Self::Posed(poses) => poses.len(),
            Self::OnBones(_) => 0,
        }
    }

    /// `Alias_BuildGPUWeights`: where `count` vertices are when the bones are as in `base`, and the
    /// four bones that pull each the most.
    fn on_bones(base: &[BoneMatrix], count: usize, mut pulls: Vec<Pull>) -> Self {
        pulls.sort_by(|a, b| {
            let heavier = b.weight.partial_cmp(&a.weight);
            (a.vertex.cmp(&b.vertex)).then(heavier.unwrap_or(Ordering::Equal))
        });
        let mut vertices = vec![BoneVertex::default(); count];
        for pull in pulls {
            let (Some(vertex), Some(bone)) = (vertices.get_mut(pull.vertex), base.get(pull.bone))
            else {
                continue;
            };
            let from_bone = pull.vertex_from_bone;
            vertex.vertex.place += bone.rotated(from_bone.place) + bone.place() * pull.weight;
            vertex.vertex.normal += bone.rotated(from_bone.normal);
            let free = vertex.weights.iter().position(|weight| *weight == 0.0);
            if let Some(free) = free {
                if let Some(weight) = vertex.weights.get_mut(free) {
                    *weight = pull.weight;
                }
                for bone in vertex.bones.iter_mut().skip(free) {
                    *bone = pull.bone;
                }
            }
        }
        for vertex in &mut vertices {
            let strength = vertex.weights.iter().fold(0.0, |sum, weight| sum + weight);
            if strength != 0.0 {
                let scale = 1.0 / f64::from(strength);
                let scaled = |weight| single(f64::from(weight) * scale);
                vertex.weights = vertex.weights.map(scaled);
            }
        }
        Self::OnBones(vertices)
    }
}

/// What a program is told of an animation, `Mod_FrameInfoForNum`.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimationInfo<'a> {
    pub name: &'a [u8],
    pub poses: usize,
    pub duration: f32,
    pub repeats: Repeats,
    pub action: i32,
}

/// A weight of one bone on one vertex, `galisskeletaltransforms_t`.
#[derive(Clone, Copy, Debug, Default)]
struct Pull {
    vertex: usize,
    bone: usize,
    /// The vertex as the bone sees it, times the weight.
    vertex_from_bone: Vertex,
    weight: f32,
}

impl AliasModel {
    /// Where the bones are in the first pose of the first animation, told from the model: what the
    /// vertices of a file without a base pose are told from.
    fn first_pose(&self) -> Pose {
        let Some(first) = self.animations.first() else {
            return Pose::new();
        };
        self.skeleton.absolute(self.pose_of(first, 0), first.space)
    }

    /// A pose of an animation; an empty one when the model has none.
    fn pose_of(&self, animation: &Animation, n: usize) -> &[BoneMatrix] {
        let pose = animation.poses.get(n).and_then(|n| self.poses.get(*n));
        pose.map_or_default(Vec::as_slice)
    }

    fn animation(&self, n: i32) -> Option<&Animation> {
        self.animations.get(usize::try_from(n).ok()?)
    }

    /// A tag between the two frames that an entity shows.
    fn tag(&self, tag: &Tag, state: &FrameState<'_>) -> Option<BoneMatrix> {
        let [from, to, ..] = state.regular.blends;
        let last = tag.frames.len().checked_sub(1)?;
        let first = usize::try_from(from.animation).ok()?.min(last);
        let second = usize::try_from(to.animation)
            .ok()
            .filter(|frame| *frame <= last)
            .unwrap_or(first);
        let (start, end) = (tag.frames.get(first)?, tag.frames.get(second)?);
        let between = if first == second {
            *start
        } else {
            start.weighed(1.0 - to.weight).plus(&end.weighed(to.weight))
        };
        Some(BoneMatrix(between.0.map(|[x, y, z, place]| {
            let [x, y, z] = Vec3::new(x, y, z).normalize().0.get();
            [x, y, z, place]
        })))
    }

    /// A bone where an entity shows it, told from the model.
    fn bone_place(&self, bone: usize, state: &FrameState<'_>) -> Option<BoneMatrix> {
        let skeleton = &self.skeleton.0;
        skeleton.get(bone)?;
        if let Some(placed) = state.placed {
            let matrix = |bone: usize| placed.bones.get(bone).copied();
            matrix(bone)?;
            return Some(match placed.space {
                BoneSpace::Absolute => matrix(bone)?,
                BoneSpace::Relative => chained(BoneMatrix::IDENTITY, bone, matrix, |bone| {
                    skeleton.get(bone)?.parent
                }),
            });
        }
        let runs = self.bone_runs(state, 0..skeleton.len());
        if runs.last().is_none_or(|run| run.bones.end <= bone) {
            return None;
        }
        let run_of = |bone: usize| runs.iter().find(|run| run.bones.contains(&bone));
        Some(chained(
            BoneMatrix::IDENTITY,
            bone,
            |bone| Some(run_of(bone)?.matrix(bone)),
            |bone| match run_of(bone)?.space {
                BoneSpace::Absolute => None,
                BoneSpace::Relative => skeleton.get(bone)?.parent,
            },
        ))
    }
}

/// Where `place`, told from a bone, is in the model: the bone's own from its parent's, and so on.
/// The parent is always a bone before it.
fn chained(
    mut place: BoneMatrix,
    bone: usize,
    matrix: impl Fn(usize) -> Option<BoneMatrix>,
    parent: impl Fn(usize) -> Option<usize>,
) -> BoneMatrix {
    let mut next = Some(bone);
    while let Some(bone) = next {
        place = matrix(bone).unwrap_or_default().times(&place);
        next = parent(bone).filter(|parent| *parent < bone);
    }
    place
}

/// A model of any format that moves.
#[derive(Clone, Debug, PartialEq)]
pub enum AnimatedModel {
    Alias(AliasModel),
    HalfLife(HalfLifeModel),
}

/// A model, and what FTE prints while it reads the model's files.
#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    pub model: AnimatedModel,
    pub messages: Vec<Message>,
}

/// Where a model's files are read from.
pub type Files<'a> = dyn Fn(&str) -> Option<Vec<u8>> + 'a;

/// Which bones a program asks about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Places {
    /// Bones alone.
    Bones,
    /// Also the places that a model is held at.
    Tags,
}

impl AnimatedModel {
    /// How many animations it has, `Mod_GetFrameCount`.
    #[must_use]
    pub const fn animation_count(&self) -> usize {
        match self {
            Self::Alias(model) => model.animations.len(),
            Self::HalfLife(model) => model.sequences.len(),
        }
    }

    /// `Mod_GetNumBones`.
    #[must_use]
    pub fn bone_count(&self, places: Places) -> usize {
        match (self, places) {
            (Self::Alias(model), Places::Tags) if model.skeleton.0.is_empty() => model.tags.len(),
            (Self::Alias(model), _) => model.skeleton.0.len(),
            (Self::HalfLife(model), Places::Bones) => model.bones.len(),
            (Self::HalfLife(model), Places::Tags) => {
                model.bones.len().saturating_add(model.attachments.len())
            }
        }
    }

    /// `Mod_GetBoneRelations`: the bones that an animation moves, told from their parents. The
    /// ones that it does not are not in the list.
    #[must_use]
    pub fn bone_relations(
        &self,
        state: &FrameState<'_>,
        first: usize,
        end: usize,
    ) -> Vec<(usize, BoneMatrix)> {
        match self {
            Self::Alias(model) => model.blended(state, first..end),
            Self::HalfLife(model) => model.relations(state).into_iter().enumerate().collect(),
        }
    }

    /// `Mod_GetBoneParent`: the bone that carries a bone.
    #[must_use]
    pub fn bone_parent(&self, bone: usize) -> Option<usize> {
        match self {
            Self::Alias(model) => model.skeleton.0.get(bone)?.parent,
            Self::HalfLife(model) => model.parent(bone),
        }
    }

    /// `Mod_GetBoneName`.
    #[must_use]
    pub fn bone_name(&self, bone: usize) -> Option<&[u8]> {
        match self {
            Self::Alias(model) => Some(&model.skeleton.0.get(bone)?.name),
            Self::HalfLife(model) => model.bone_name(bone),
        }
    }

    /// `Mod_TagNumForName`: the bone or tag with a name, from `first` on.
    #[must_use]
    pub fn tag_named(&self, name: &[u8], first: usize) -> Option<usize> {
        fn named<'a>(
            mut names: impl Iterator<Item = (usize, &'a Vec<u8>)>,
            wanted: &[u8],
        ) -> Option<usize> {
            names.find(|(_, name)| *name == wanted).map(|(n, _)| n)
        }
        match self {
            Self::Alias(model) => {
                let bones = model.skeleton.0.iter().map(|bone| &bone.name).enumerate();
                let tags = model.tags.iter().map(|tag| &tag.name).enumerate();
                named(bones.skip(first), name).or_else(|| named(tags.skip(first), name))
            }
            Self::HalfLife(model) => {
                named(model.bones.iter().map(|bone| &bone.name).enumerate(), name)
            }
        }
    }

    /// `Mod_GetTag`: where a bone or tag is in the model.
    #[must_use]
    pub fn tag_place(&self, tag: usize, state: &FrameState<'_>) -> Option<BoneMatrix> {
        match self {
            Self::Alias(model) if model.skeleton.0.is_empty() => {
                model.tag(model.tags.get(tag)?, state)
            }
            Self::Alias(model) => model.bone_place(tag, state),
            Self::HalfLife(model) => model.tag_place(tag, state),
        }
    }

    /// `Mod_FrameNumForName`.
    #[must_use]
    pub fn animation_named(&self, name: &[u8]) -> Option<usize> {
        match self {
            Self::Alias(model) => model.animations.iter().position(|known| known.name == name),
            Self::HalfLife(model) => model.sequences.iter().position(|known| known.name == name),
        }
    }

    /// `Mod_FrameNumForAction`: one of the animations with an action, by their weights. `chance`
    /// is from 0 to 1.
    #[must_use]
    pub fn animation_for_action(&self, action: i32, chance: f32) -> Option<usize> {
        match self {
            Self::Alias(model) => {
                let with = || {
                    let all = model.animations.iter().enumerate();
                    all.filter(|(_, animation)| animation.action == action)
                };
                let total = with().fold(0.0_f32, |sum, (_, known)| sum + known.action_weight);
                let mut left = total * chance;
                for (n, animation) in with() {
                    if left <= animation.action_weight {
                        return Some(n);
                    }
                    left -= animation.action_weight;
                }
                None
            }
            Self::HalfLife(model) => model.sequence_for_action(action, chance),
        }
    }

    /// `Mod_GetModelEvent`: an event of an animation, by its place in the list. A place before the
    /// first is the first in every format but Half-Life's (FTEMDL-3.7).
    #[must_use]
    pub fn event(&self, animation: i32, n: i32) -> Option<ModelEvent> {
        match self {
            Self::Alias(model) => {
                let n = usize::try_from(n).unwrap_or(0);
                model.animation(animation)?.events.get(n).cloned()
            }
            Self::HalfLife(model) => model.event(animation, n),
        }
    }

    /// How long it takes until the events of an animation happen again: `None` for one that does
    /// not repeat. FTE multiplies the poses of an [`AliasModel`]'s animation by its rate, where it
    /// would have to divide (FTEMDL-3.6).
    #[must_use]
    pub fn event_period(&self, animation: i32) -> Option<f32> {
        let period = match self {
            Self::Alias(model) => {
                let known = model.animation(animation)?;
                (known.repeats == Repeats::Loop)
                    .then(|| known.rate * count_as_float(known.poses.len()))
            }
            Self::HalfLife(model) => {
                let info = model.info(animation)?;
                (info.repeats == Repeats::Loop).then_some(info.duration)
            }
        };
        period.filter(|period| *period != 0.0)
    }

    /// `Mod_FrameInfoForNum`. A Half-Life model answers a number that it does not have with its
    /// first animation.
    #[must_use]
    pub fn animation_info(&self, n: i32) -> Option<AnimationInfo<'_>> {
        match self {
            Self::Alias(model) => {
                let animation = model.animation(n)?;
                Some(AnimationInfo {
                    name: &animation.name,
                    poses: animation.poses.len(),
                    duration: animation.duration(),
                    repeats: animation.repeats,
                    action: animation.action,
                })
            }
            Self::HalfLife(model) => model.info(n),
        }
    }

    /// `Mod_LoadModelWorker`: reads the model in `bytes`, whose format its first bytes tell.
    ///
    /// # Errors
    ///
    /// What FTE prints when it refuses the model.
    pub fn read(name: &str, bytes: &[u8], files: &Files<'_>) -> Result<Loaded, ModelError> {
        reading::Loader::new(name, files).read(bytes)
    }
}

/// `Q_strncpyz` into a `char name[64]`: a name up to its 0, with no more than it keeps.
fn shortened(name: &[u8]) -> Vec<u8> {
    let end = name
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(name.len());
    let end = end.min(LONGEST_NAME);
    name.get(..end).unwrap_or_default().to_vec()
}

/// The poses of an animation that starts at `first`, of a model that has `count`.
fn poses(first: usize, length: usize, count: usize) -> Vec<usize> {
    (first..first.saturating_add(length).min(count)).collect()
}

/// An `int` as C's `float`.
#[expect(
    clippy::cast_precision_loss,
    reason = "spec FTEMDL-6.4: C's (float)n rounds to nearest even, which `as f32` is"
)]
const fn int_as_float(number: i32) -> f32 {
    number as f32
}

/// A float as C puts it in an `int`; the nearest that fits for one that does not.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec FTEMDL-2.2: C's conversion of a float to an int, which drops the fraction"
)]
const fn whole(value: f32) -> i32 {
    value as i32
}

/// A count as a float.
#[expect(
    clippy::cast_precision_loss,
    reason = "spec FTEMDL-3.5: `numposes/group->rate` divides an int by a float"
)]
const fn count_as_float(count: usize) -> f32 {
    count as f32
}
