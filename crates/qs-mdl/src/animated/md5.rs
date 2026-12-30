// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/com_mesh.c, Mod_LoadMD5MeshModel, Mod_ParseMD5MeshModel, Mod_ParseMD5Anim, Mod_LoadCompositeAnim, GenMatrix

//! Doom 3's models as FTE reads them (FTEMDL-13), and FTE's own files that name a model and its
//! animations. The rerelease's rules for the same files are [`crate::md5`]'s.

use std::collections::BTreeMap;

use qs_bytes::atof::atof;
use qs_units::{Bounds, Vec3};

use super::messages::ModelError;
use super::reading::{Loader, Words, file_name, without_extensions, without_path};
use super::{
    AliasModel, Animation, Bone, BoneMatrix, BoneSpace, Pose, Pull, Repeats, Skin, SkinFrame,
    Surface, Vertex, Vertices, shortened,
};
use crate::mdl::make::single;

/// `MD5Version`.
const VERSION: i32 = 10;
/// How many parts of a bone move: a place and three parts of a turn.
const PARTS: usize = 6;
/// Poses in a second of an animation whose poses are animations of their own, when the model's
/// file is alone and when an `EXTERNALANIM` file asks for them.
const ALONE_RATE: f32 = 10.0;
const FRAMES_RATE: f32 = 24.0;
/// Pictures in a second of a skin that the rerelease's files make.
const SKIN_SPEED: f32 = 5.0;
/// How many digits a skin's numbers have.
const MOST_SKINS: usize = 100;

/// `GenMatrix`: a bone at a place, turned by a quaternion whose last part is told from the others.
fn bone_matrix([x, y, z, qx, qy, qz]: [f32; PARTS]) -> BoneMatrix {
    let left = 1.0 - (qx * qx) - (qy * qy) - (qz * qz);
    let qw = if left < 0.0 {
        0.0
    } else {
        -single(f64::from(left).sqrt())
    };
    BoneMatrix::turned(Vec3::new(x, y, z), [qx, qy, qz, qw], Vec3::splat(1.0))
}

/// Which file is read, for the messages about it.
#[derive(Clone, Copy)]
enum Part {
    Mesh,
    Animation,
}

impl Words<'_> {
    /// The next word has to be `wanted`.
    fn expect(&mut self, wanted: &'static str, part: Part) -> Result<(), ModelError> {
        if self.word() == wanted.as_bytes() {
            return Ok(());
        }
        Err(ModelError::error_about(
            match part {
                Part::Mesh => "MD5MESH: expected {?}",
                Part::Animation => "MD5ANIM: expected {?}",
            },
            wanted,
        ))
    }

    /// `( x y z )`.
    fn three(&mut self, part: Part) -> Result<[f32; 3], ModelError> {
        self.expect("(", part)?;
        let numbers = [self.float(), self.float(), self.float()];
        self.expect(")", part)?;
        Ok(numbers)
    }

    /// A place and a turn.
    fn place_and_turn(&mut self, part: Part) -> Result<[f32; PARTS], ModelError> {
        let ([x, y, z], [qx, qy, qz]) = (self.three(part)?, self.three(part)?);
        Ok([x, y, z, qx, qy, qz])
    }

    /// A number that has to be less than `count`.
    fn below(&mut self, count: i32, error: &'static str) -> Result<usize, ModelError> {
        let number = self.int();
        usize::try_from(number)
            .ok()
            .filter(|_| number < count)
            .ok_or_else(|| ModelError::error(error))
    }
}

/// `vert`: a vertex's place on the picture, and which weights are its.
struct VertexLine {
    texture: [f32; 2],
    weights: core::ops::Range<usize>,
}

/// `weight`: how strongly a bone pulls, and where the vertex is from the bone.
struct WeightLine {
    bone: usize,
    weight: f32,
    place: Vec3,
}

/// A `mesh` section, by the numbers of its lines.
#[derive(Default)]
struct MeshSection {
    vertex_count: i32,
    triangle_count: i32,
    weight_count: i32,
    vertices: BTreeMap<usize, VertexLine>,
    triangles: BTreeMap<usize, [usize; 3]>,
    weights: BTreeMap<usize, WeightLine>,
    skins: Vec<Skin>,
}

/// What an animation's file has.
struct Moves {
    bones: Vec<Bone>,
    rate: f32,
    poses: Vec<Pose>,
    bounds: Option<Bounds>,
}

/// How an `EXTERNALANIM` file uses an animation.
#[derive(Clone, Copy)]
enum Use {
    Whole(Repeats),
    PoseByPose,
}

impl Loader<'_> {
    pub(super) fn read_md5_mesh(&mut self, bytes: &[u8]) -> Result<AliasModel, ModelError> {
        let mut model = self.md5_mesh(bytes)?;
        // A mesh with one file of animations beside it gets each pose of it as an animation.
        let is_base_alone =
            (model.animations.iter()).all(|animation| animation.space == BoneSpace::Absolute);
        let name = [without_extensions(self.name), ".md5anim"].concat();
        if is_base_alone && let Some(file) = self.file(&name) {
            match Moves::read(&file, &model) {
                Ok(moves) if !moves.poses.is_empty() => {
                    model.animations.clear();
                    let count = moves.poses.len();
                    let first = model.take(moves);
                    for n in 0..count {
                        model.animations.push(Animation {
                            name: shortened(format!("{name}_{n}").as_bytes()),
                            poses: vec![first.saturating_add(n)],
                            rate: ALONE_RATE,
                            action: 0,
                            ..Animation::default()
                        });
                    }
                }
                Ok(_) | Err(ModelError::Truncated) => {}
                Err(ModelError::Refused(message)) => self.say(message),
            }
        }
        model.flags = self.replaced_flags();
        self.read_events(&mut model);
        Ok(model)
    }

    /// `Mod_ParseMD5MeshModel`: the model of an `.md5mesh`, or one that is only an animation.
    fn md5_mesh(&mut self, bytes: &[u8]) -> Result<AliasModel, ModelError> {
        let mut words = Words::new(bytes);
        if words.word() != b"MD5Version" {
            return Err(ModelError::error(
                "MD5 model without MD5Version identifier first",
            ));
        }
        if words.int() != VERSION {
            return Err(ModelError::error("MD5 model with unsupported MD5Version"));
        }
        let mut model = AliasModel::default();
        let (mut joints, mut meshes) = (0, 0);
        let mut around: Option<Bounds> = None;
        while let Some(word) = words.next() {
            match word.as_slice() {
                b"numFrames" => return Self::md5_moves_alone(bytes),
                b"commandline" => {
                    words.next();
                }
                b"numJoints" => {
                    if joints != 0 {
                        return Err(ModelError::error("MD5MESH: numJoints was already declared"));
                    }
                    joints = words.int();
                    if joints <= 0 {
                        return Err(ModelError::error("MD5MESH: Needs some joints"));
                    }
                }
                b"numMeshes" => {
                    if meshes != 0 {
                        return Err(ModelError::error("MD5MESH: numMeshes was already declared"));
                    }
                    meshes = words.int();
                    if meshes <= 0 {
                        return Err(ModelError::error("MD5MESH: Needs some meshes"));
                    }
                }
                b"joints" => {
                    if model.base.is_some() {
                        return Err(ModelError::error("MD5MESH: Duplicate joints section"));
                    }
                    if joints == 0 {
                        return Err(ModelError::error(
                            "MD5MESH: joints section before (or without) numjoints",
                        ));
                    }
                    model.read_joints(&mut words, joints)?;
                }
                b"mesh" => {
                    if meshes == 0 {
                        return Err(ModelError::error(
                            "MD5MESH: mesh section before (or without) nummeshes",
                        ));
                    }
                    let Some(base) = &model.base else {
                        return Err(ModelError::error("MD5MESH: mesh must come after joints"));
                    };
                    let section = self.md5_section(&mut words, joints)?;
                    let surface = section.into_surface(without_path(self.name).as_bytes(), base)?;
                    if let Some(bounds) = Bounds::around(&surface.places()) {
                        around = Some(around.map_or(bounds, |all| all.joined(bounds)));
                    }
                    model.surfaces.push(surface);
                }
                _ => {
                    return Err(ModelError::error_about(
                        "Unrecognised token in MD5 model ({?})",
                        word,
                    ));
                }
            }
        }
        if model.surfaces.is_empty() {
            return Err(ModelError::error("MD5MESH: No meshes"));
        }
        model.bounds = around.unwrap_or_default();
        Ok(model)
    }

    /// A model that is only an animation.
    fn md5_moves_alone(bytes: &[u8]) -> Result<AliasModel, ModelError> {
        let mut model = AliasModel::default();
        let moves = Moves::read(bytes, &model)?;
        let animation = moves.animation(0);
        model.take(moves);
        model.animations.push(animation);
        Ok(model)
    }

    /// The lines of a `mesh`, up to its `}`.
    fn md5_section(&self, words: &mut Words<'_>, joints: i32) -> Result<MeshSection, ModelError> {
        const VERTEX: &str = "MD5MESH: vertex out of range";
        words.expect("{", Part::Mesh)?;
        let mut mesh = MeshSection::default();
        loop {
            let Some(word) = words.next() else {
                return Err(ModelError::error("MD5MESH: unexpected eof"));
            };
            match word.as_slice() {
                b"}" => return Ok(mesh),
                b"shader" => mesh.skins = self.md5_skins(&words.word()),
                b"numverts" => {
                    if mesh.vertex_count != 0 {
                        return Err(ModelError::error("MD5MESH: numverts was already specified"));
                    }
                    mesh.vertex_count = words.int();
                    if mesh.vertex_count < 0 {
                        return Err(ModelError::error("MD5MESH: numverts cannot be negative"));
                    }
                }
                b"vert" => {
                    let n = words.below(mesh.vertex_count, VERTEX)?;
                    words.expect("(", Part::Mesh)?;
                    let texture = [words.float(), words.float()];
                    words.expect(")", Part::Mesh)?;
                    let first = usize::try_from(words.int()).unwrap_or(usize::MAX);
                    let count = usize::try_from(words.int()).unwrap_or_default();
                    let weights = first..first.saturating_add(count);
                    mesh.vertices.insert(n, VertexLine { texture, weights });
                }
                b"numtris" => {
                    if mesh.triangle_count != 0 {
                        return Err(ModelError::error("MD5MESH: numtris was already specified"));
                    }
                    mesh.triangle_count = words.int();
                    if mesh.triangle_count < 0 {
                        return Err(ModelError::error("MD5MESH: numverts cannot be negative"));
                    }
                }
                b"tri" => {
                    let n = words.below(mesh.triangle_count, VERTEX)?;
                    let corners = [words.int(), words.int(), words.int()];
                    let corners = corners.map(|n| usize::try_from(n).unwrap_or(usize::MAX));
                    mesh.triangles.insert(n, corners);
                }
                b"numweights" => {
                    if mesh.weight_count != 0 {
                        return Err(ModelError::error(
                            "MD5MESH: numweights was already specified",
                        ));
                    }
                    mesh.weight_count = words.int();
                }
                b"weight" => {
                    let n = words.below(mesh.weight_count, "MD5MESH: weight out of range")?;
                    let bone = words.below(joints, "MD5MESH: weight specifies bad bone")?;
                    let weight = words.float();
                    let place = Vec3::from(words.three(Part::Mesh)?);
                    let place = place * weight;
                    mesh.weights.insert(
                        n,
                        WeightLine {
                            bone,
                            weight,
                            place,
                        },
                    );
                }
                _ => {
                    return Err(ModelError::error_about(
                        "MD5MESH: Unrecognised token inside mesh ({?})",
                        word,
                    ));
                }
            }
        }
    }

    /// The skins of a shader. Its name without a folder is the start of the names of the
    /// rerelease's pictures, `NAME_skin_picture.lmp`, when there are such files.
    fn md5_skins(&self, shader: &[u8]) -> Vec<Skin> {
        let folders = self
            .name
            .len()
            .saturating_sub(without_path(self.name).len());
        let folder = self.name.get(..folders).unwrap_or_default();
        let base = [folder, &file_name(shader)].concat();
        let picture = |skin: usize, frame: usize| {
            let name = format!("{base}_{skin:02}_{frame:02}.lmp");
            self.file(&name).map(|_| SkinFrame {
                shader: shortened(name.as_bytes()),
                ..SkinFrame::default()
            })
        };
        let mut skins = Vec::new();
        if !shader.contains(&b'/') {
            for skin in 0..MOST_SKINS {
                let frames: Vec<_> = (0..MOST_SKINS)
                    .map_while(|frame| picture(skin, frame))
                    .collect();
                if frames.is_empty() {
                    break;
                }
                skins.push(Skin {
                    name: Vec::new(),
                    frames,
                    speed: SKIN_SPEED,
                });
            }
        }
        if skins.is_empty() {
            skins.push(Skin::of_shader(shader, 1.0));
        }
        skins
    }

    /// `Mod_LoadCompositeAnim`: a file that names a model, then its animations.
    pub(super) fn read_external_animations(
        &mut self,
        bytes: &[u8],
    ) -> Result<AliasModel, ModelError> {
        let mut words = Words::new(bytes);
        words.next();
        if words.word() != b"model" {
            return Err(ModelError::error(
                "EXTERNALANIM: model must be defined immediatly after the header",
            ));
        }
        let name = words.word();
        let Some(file) = self.file(&file_name(&name)) else {
            return Err(ModelError::error_about("Couldn't open {?} (from {})", name));
        };
        let mut model = self.md5_mesh(&file)?;
        while let Some(word) = words.next() {
            let how = match word.as_slice() {
                b"group" => Use::Whole(Repeats::Loop),
                b"clampgroup" => Use::Whole(Repeats::Hold),
                b"frames" => Use::PoseByPose,
                _ => {
                    return Err(ModelError::error("EXTERNALANIM: unrecognised token ({})"));
                }
            };
            let name = words.word();
            let Some(file) = self.file(&file_name(&name)) else {
                continue;
            };
            let moves = Moves::read(&file, &model)?;
            let mut animation = moves.animation(model.poses.len());
            animation.name = shortened(&name);
            model.take(moves);
            match how {
                Use::Whole(repeats) => model.animations.push(Animation {
                    repeats,
                    ..animation
                }),
                Use::PoseByPose => {
                    let poses = core::mem::take(&mut animation.poses);
                    let one = |pose| Animation {
                        poses: vec![pose],
                        repeats: Repeats::Hold,
                        rate: FRAMES_RATE,
                        ..animation.clone()
                    };
                    model.animations.extend(poses.into_iter().map(one));
                }
            }
        }
        model.flags = self.replaced_flags();
        self.read_events(&mut model);
        Ok(model)
    }
}

impl MeshSection {
    fn into_surface(self, name: &[u8], base: &Pose) -> Result<Surface, ModelError> {
        const NO_WEIGHTS: &str = "MD5MESH: weights not set on vertex";
        let mut surface = Surface::new(name, 0);
        let mut pulls = Vec::new();
        let count = usize::try_from(self.vertex_count).unwrap_or_default();
        if self.vertices.len() != count {
            return Err(ModelError::error(NO_WEIGHTS));
        }
        for (n, vertex) in self.vertices {
            if vertex.weights.is_empty() {
                return Err(ModelError::error(NO_WEIGHTS));
            }
            surface.texture_places.push(vertex.texture);
            for weight in vertex.weights {
                let weight = self.weights.get(&weight).ok_or(ModelError::Truncated)?;
                pulls.push(Pull {
                    vertex: n,
                    bone: weight.bone,
                    vertex_from_bone: Vertex {
                        place: weight.place,
                        normal: Vec3::default(),
                    },
                    weight: weight.weight,
                });
            }
        }
        surface.triangles = self.triangles.into_values().collect();
        surface.vertices = Vertices::on_bones(base, count, pulls);
        surface.skins = self.skins;
        Surface::smooth(core::slice::from_mut(&mut surface));
        Ok(surface)
    }
}

impl Moves {
    /// `Mod_ParseMD5Anim`: an `.md5anim` for a model, whose bones it has to have when the model
    /// has some.
    fn read(bytes: &[u8], model: &AliasModel) -> Result<Self, ModelError> {
        const PART: Part = Part::Animation;
        let mut words = Words::new(bytes);
        words.expect("MD5Version", PART)?;
        words.expect("10", PART)?;
        words.expect("commandline", PART)?;
        words.next();
        words.expect("numFrames", PART)?;
        let frames = words.int();
        words.expect("numJoints", PART)?;
        let joints = usize::try_from(words.int()).unwrap_or_default();
        words.expect("frameRate", PART)?;
        let rate = words.float();
        words.expect("numAnimatedComponents", PART)?;
        let components = words.int();
        let known = &model.skeleton.0;
        if !known.is_empty() && known.len() != joints {
            return Err(ModelError::error("MD5ANIM: number of bones doesn't match"));
        }

        words.expect("hierarchy", PART)?;
        words.expect("{", PART)?;
        let mut bones = Vec::new();
        let mut moved = Vec::new();
        for n in 0..joints {
            let name = words.next().ok_or(ModelError::Truncated)?;
            let parent = words.word();
            let bone = Bone::new(&name, super::reading::atoi(&parent), n);
            if let Some(known) = known.get(n) {
                const OTHER: &str = "MD5ANIM: bone name doesn't match ({?})";
                if known.name != name {
                    return Err(ModelError::error_about(OTHER, name));
                }
                if known.parent != bone.parent {
                    return Err(ModelError::error_about(OTHER, parent));
                }
            }
            bones.push(bone);
            moved.push((
                words.int(),
                usize::try_from(words.int()).unwrap_or_default(),
            ));
        }
        words.expect("}", PART)?;

        words.expect("bounds", PART)?;
        words.expect("{", PART)?;
        let mut bounds: Option<Bounds> = None;
        for _ in 0..frames {
            // FTE reads these with `atoi`, so without their fractions.
            for _ in 0..2 {
                let corner = words.three(PART)?.map(f32::trunc);
                let corner = Vec3::from(corner);
                bounds = Some(bounds.map_or_else(|| Bounds::at(corner), |all| all.with(corner)));
            }
        }
        words.expect("}", PART)?;

        words.expect("baseframe", PART)?;
        words.expect("{", PART)?;
        let base = (0..joints)
            .map(|_| words.place_and_turn(PART))
            .collect::<Result<Vec<_>, _>>()?;
        words.expect("}", PART)?;

        let mut poses = Vec::new();
        for n in 0..frames {
            words.expect("frame", PART)?;
            if words.int() != n {
                return Err(ModelError::error_about(
                    "MD5ANIM: expected frame {?}",
                    n.to_string(),
                ));
            }
            words.expect("{", PART)?;
            let numbers = (0..components)
                .map(|_| words.next().map(|word| single(atof(&word))))
                .collect::<Option<Vec<f32>>>()
                .ok_or(ModelError::Truncated)?;
            words.expect("}", PART)?;
            let bones = base.iter().zip(&moved);
            poses.push(
                bones
                    .map(|(base, (parts, first))| {
                        let mut numbers = numbers.iter().skip(*first);
                        let mut bone = *base;
                        for (n, part) in bone.iter_mut().enumerate() {
                            if parts >> n & 1 != 0 {
                                *part = numbers.next().copied().unwrap_or_default();
                            }
                        }
                        bone_matrix(bone)
                    })
                    .collect(),
            );
        }
        Ok(Self {
            bones,
            rate,
            poses,
            bounds,
        })
    }

    /// The whole of it as one animation, in a model that has `first` poses before it.
    fn animation(&self, first: usize) -> Animation {
        Animation {
            poses: (first..first.saturating_add(self.poses.len())).collect(),
            repeats: Repeats::Loop,
            rate: self.rate,
            action: 0,
            ..Animation::default()
        }
    }
}

impl AliasModel {
    /// Adds the poses of an animation, and gives the number of the first. A model without bones
    /// gets the animation's.
    fn take(&mut self, moves: Moves) -> usize {
        if self.skeleton.0.is_empty() {
            self.skeleton.0 = moves.bones;
        }
        if self.base.is_none()
            && let Some(pose) = moves.poses.first()
        {
            let base = self.skeleton.absolute(pose, BoneSpace::Relative);
            self.skeleton.set_base(&base);
            self.base = Some(base);
        }
        if let Some(bounds) = moves.bounds {
            self.bounds = self.bounds.joined(bounds);
        }
        let first = self.poses.len();
        self.poses.extend(moves.poses);
        first
    }

    /// The `joints` section: the bones, and where they are in the self.
    fn read_joints(&mut self, words: &mut Words<'_>, count: i32) -> Result<(), ModelError> {
        words.expect("{", Part::Mesh)?;
        let mut base = Pose::new();
        for n in 0..usize::try_from(count).unwrap_or_default() {
            let name = words.word();
            let parent = words.int();
            let bone = Bone::new(&name, parent, n);
            if parent >= 0 && bone.parent.is_none() {
                return Err(ModelError::error("MD5MESH: joints parent's must be lower"));
            }
            if (parent < 0 && n != 0) || (n == 0 && parent != -1) {
                return Err(ModelError::error(
                    "MD5MESH: Only the root joint may have a negative parent",
                ));
            }
            self.skeleton.0.push(bone);
            base.push(bone_matrix(words.place_and_turn(Part::Mesh)?));
        }
        words.expect("}", Part::Mesh)?;
        self.skeleton.set_base(&base);
        self.animations.push(Animation {
            name: b"base".to_vec(),
            space: BoneSpace::Absolute,
            poses: vec![0],
            rate: 1.0,
            action: 0,
            ..Animation::default()
        });
        self.poses.push(base.clone());
        self.base = Some(base);
        Ok(())
    }
}
