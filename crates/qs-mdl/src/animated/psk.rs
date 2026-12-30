// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/com_mesh.c, Mod_LoadPSKModel, PSKGenMatrix

//! Unreal's models (FTEMDL-10): a `.psk` file has the mesh and its bones, and a `.psa` file of the
//! same name has the animations.

use qs_units::Vec3;

use super::messages::{Message, ModelError, Severity};
use super::reading::{Bytes, Loader, bytes_at, without_extension};
use super::{
    AliasModel, Animation, Bone, BoneMatrix, BoneSpace, BoneVertex, PULLS, Pose, Repeats, Skeleton,
    Skin, Surface, Vertex, Vertices,
};

/// `char id[20]` of a chunk.
const CHUNK_NAME: usize = 20;
/// `char name[64]`.
const NAME: usize = 64;
/// The size of a record of each chunk that is read.
const POINT: usize = 12;
const CORNER: usize = 16;
const FACE: usize = 12;
const MATERIAL: usize = 88;
const BONE: usize = 120;
const WEIGHT: usize = 12;
const ANIMATION: usize = 168;
const KEY: usize = 32;
const SCALE_KEY: usize = 16;
/// What is between the fields of `pskaniminfo_t` that are read: its numbers of bones and what is
/// not known; and its rate and first frame.
const BEFORE_RATE: usize = 24;
/// Poses in a second of a model without animations, and pictures in a second of a skin.
const RATE: f32 = 10.0;

/// `pskchunk_t`: a list of records.
struct Chunk<'a> {
    name: Vec<u8>,
    version: i32,
    size: usize,
    count: usize,
    records: &'a [u8],
}

impl<'a> Chunk<'a> {
    /// The chunks of a file.
    fn all(bytes: &'a [u8]) -> Result<Vec<Self>, ModelError> {
        let mut file = bytes_at(bytes, 0);
        let mut chunks = Vec::new();
        while file.pos() < bytes.len() {
            let name = file.name(CHUNK_NAME)?;
            let version = file.int()?;
            let (size, count) = (file.size()?, file.size()?);
            let length = size.checked_mul(count).ok_or(ModelError::Truncated)?;
            chunks.push(Self {
                name,
                version,
                size,
                count,
                records: file.take(length)?,
            });
        }
        Ok(chunks)
    }

    /// Whether it is the chunk with a name, and has records of the size that the name has.
    fn is(&self, name: &str, size: usize) -> bool {
        self.name == name.as_bytes() && self.size == size
    }

    /// Reads each record.
    fn read<T>(
        &self,
        mut one: impl FnMut(usize, &mut Bytes<'_>) -> Result<T, ModelError>,
    ) -> Result<Vec<T>, ModelError> {
        let records = self.records.chunks_exact(self.size.max(1)).enumerate();
        records
            .map(|(n, record)| one(n, &mut bytes_at(record, 0)))
            .collect()
    }

    /// What FTE says of a chunk that it does not know.
    fn unknown(&self) -> Message {
        let name = String::from_utf8_lossy(&self.name);
        let word = format!(
            "{name} of {} size with version {}.",
            self.size, self.version
        );
        Message::new(Severity::Error, "{} has unsupported chunk {?}").about(word)
    }
}

/// `pskvtxw_t`: a point, and its place on the picture.
struct Corner {
    point: usize,
    texture: [f32; 2],
}

/// `pskface_t`.
struct Face {
    corners: [usize; 3],
    material: usize,
}

/// `pskboneinfo_t`: a bone, and where it is told from its parent.
struct BoneRecord {
    name: Vec<u8>,
    parent: i32,
    place: BoneMatrix,
}

/// `pskrawweights_t`.
struct Weight {
    weight: f32,
    point: usize,
    bone: usize,
}

/// What a `.psk` file has.
#[derive(Default)]
struct Mesh {
    points: Vec<Vec3>,
    corners: Vec<Corner>,
    faces: Vec<Face>,
    materials: Vec<Vec<u8>>,
    bones: Vec<BoneRecord>,
    weights: Vec<Weight>,
}

impl Mesh {
    fn read(bytes: &[u8]) -> Result<Self, ModelError> {
        let mut mesh = Self::default();
        for chunk in Chunk::all(bytes)? {
            if chunk.is("ACTRHEAD", 0) && chunk.count == 0 {
            } else if chunk.is("PNTS0000", POINT) {
                mesh.points = chunk.read(|_, file| file.vector())?;
            } else if chunk.is("VTXW0000", CORNER) {
                mesh.corners = chunk.read(|_, file| {
                    let point = usize::from(file.ushort()?);
                    let _unknown = file.ushort()?;
                    Ok(Corner {
                        point,
                        texture: [file.float()?, file.float()?],
                    })
                })?;
            } else if chunk.is("FACE0000", FACE) {
                mesh.faces = chunk.read(|_, file| {
                    let corners = [file.ushort()?, file.ushort()?, file.ushort()?];
                    let [material, _unknown] = file.ushort()?.to_le_bytes();
                    Ok(Face {
                        corners: corners.map(usize::from),
                        material: usize::from(material),
                    })
                })?;
            } else if chunk.is("MATT0000", MATERIAL) {
                mesh.materials = chunk.read(|_, file| file.name(NAME))?;
            } else if chunk.is("REFSKELT", BONE) {
                mesh.bones = chunk.read(BoneRecord::read)?;
            } else if chunk.is("RAWWEIGHTS", WEIGHT) {
                mesh.weights = chunk.read(|_, file| {
                    Ok(Weight {
                        weight: file.float()?,
                        point: file.size()?,
                        bone: file.size()?,
                    })
                })?;
            } else {
                return Err(ModelError::Refused(chunk.unknown()));
            }
        }
        if mesh.points.is_empty()
            || mesh.corners.is_empty()
            || mesh.faces.is_empty()
            || mesh.materials.is_empty()
            || mesh.bones.is_empty()
            || mesh.weights.is_empty()
        {
            return Err(ModelError::Truncated);
        }
        Ok(mesh)
    }

    /// The bones, and where they are in the model.
    fn skeleton(&self) -> Result<(Skeleton, Pose), ModelError> {
        let mut skeleton = Skeleton::default();
        for (n, record) in self.bones.iter().enumerate() {
            let is_root = n == 0 && record.parent == 0;
            let bone = Bone::new(record.name.trim_ascii_end(), record.parent, n);
            if !is_root && record.parent != -1 && bone.parent.is_none() {
                return Err(ModelError::plain("Invalid bones"));
            }
            skeleton.0.push(bone);
        }
        let relative: Pose = self.bones.iter().map(|bone| bone.place).collect();
        let base = skeleton.absolute(&relative, BoneSpace::Relative);
        skeleton.set_base(&base);
        Ok((skeleton, base))
    }

    /// The vertices, each with the four bones that pull its point the most.
    fn vertices(&self) -> Result<Vertices, ModelError> {
        let mut weights: Vec<Vec<&Weight>> = Vec::new();
        weights.resize_with(self.points.len(), Vec::new);
        for weight in &self.weights {
            if let Some(of_point) = weights.get_mut(weight.point) {
                of_point.push(weight);
            }
        }
        let vertices = self.corners.iter().map(|corner| {
            let place = self.points.get(corner.point).ok_or(ModelError::Truncated)?;
            let mut vertex = BoneVertex {
                vertex: Vertex {
                    place: *place,
                    ..Vertex::default()
                },
                ..BoneVertex::default()
            };
            for weight in weights.get(corner.point).into_iter().flatten() {
                vertex.add_weight(weight.bone, weight.weight);
            }
            let sum = vertex.weights.iter().fold(0.0, |sum, weight| sum + weight);
            if sum != 0.0 {
                vertex.weights = vertex.weights.map(|weight| weight * (1.0 / sum));
            }
            Ok(vertex)
        });
        Ok(Vertices::OnBones(vertices.collect::<Result<_, _>>()?))
    }
}

impl BoneVertex {
    /// Keeps a bone that pulls more than the weakest one kept so far, in place of that one.
    pub(super) fn add_weight(&mut self, bone: usize, weight: f32) {
        let mut least = weight;
        let mut weakest = None;
        for n in 0..PULLS {
            let kept = self.weights.get(n).copied().unwrap_or_default();
            if least > kept {
                least = kept;
                weakest = Some(n);
                if kept == 0.0 {
                    break;
                }
            }
        }
        let Some(n) = weakest else {
            return;
        };
        if let (Some(kept), Some(kept_bone)) = (self.weights.get_mut(n), self.bones.get_mut(n)) {
            *kept = weight;
            *kept_bone = bone;
        }
    }
}

/// `pskaniminfo_t`.
struct AnimationRecord {
    name: Vec<u8>,
    rate: f32,
    first: usize,
    count: usize,
}

/// What a `.psa` file has.
struct Moves {
    animations: Vec<AnimationRecord>,
    /// Told from each bone's parent.
    poses: Vec<Pose>,
    /// How many keys the poses are made of: one for each bone of each pose.
    keys: usize,
}

impl BoneRecord {
    /// `n` counts the bones: every one but the first has two more parts of its turn the other way.
    fn read_turn(file: &mut Bytes<'_>, n: usize) -> Result<[f32; 4], ModelError> {
        let [x, y, z, w] = [file.float()?, file.float()?, file.float()?, file.float()?];
        Ok(if n == 0 {
            [x, -y, z, w]
        } else {
            [-x, -y, -z, w]
        })
    }

    fn read(n: usize, file: &mut Bytes<'_>) -> Result<Self, ModelError> {
        let name = file.name(NAME)?;
        let (_unknown, _children) = (file.int()?, file.int()?);
        let parent = file.int()?;
        let turn = Self::read_turn(file, n)?;
        let place = file.vector()?;
        Ok(Self {
            name,
            parent,
            place: BoneMatrix::turned(place, turn, Vec3::splat(1.0)),
        })
    }
}

impl Moves {
    /// The animations of `bytes` for a mesh with `bones`. Where FTE prints why it does not take
    /// them, that is the error.
    fn read(bytes: &[u8], bones: &[BoneRecord]) -> Result<Self, ModelError> {
        let mut animations = Vec::new();
        let mut keys: Vec<BoneMatrix> = Vec::new();
        let mut places: Vec<usize> = (0..bones.len()).collect();
        for chunk in Chunk::all(bytes)? {
            if chunk.is("ANIMHEAD", 0) && chunk.count == 0 || chunk.is("SCALEKEYS", SCALE_KEY) {
            } else if chunk.is("BONENAMES", BONE) {
                if chunk.count != bones.len() {
                    return Err(ModelError::plain("PSK/PSA bone counts do not match"));
                }
                let names = chunk.read(|_, file| file.name(NAME))?;
                places = bones
                    .iter()
                    .enumerate()
                    .map(|(n, bone)| {
                        if names.get(n) == Some(&bone.name) {
                            return Ok(n);
                        }
                        let place = names.iter().position(|name| *name == bone.name);
                        place.ok_or_else(|| {
                            ModelError::Refused(
                                Message::new(
                                    Severity::Plain,
                                    "PSK bone {?} does not exist in PSA {}",
                                )
                                .about(bone.name.clone()),
                            )
                        })
                    })
                    .collect::<Result<_, _>>()?;
            } else if chunk.is("ANIMINFO", ANIMATION) {
                animations = chunk.read(|_, file| {
                    let name = file.name(NAME)?;
                    let _group = file.name(NAME)?;
                    file.take(BEFORE_RATE)?;
                    let rate = file.float()?;
                    let _unknown = file.int()?;
                    Ok(AnimationRecord {
                        name,
                        rate,
                        first: file.size()?,
                        count: file.size()?,
                    })
                })?;
            } else if chunk.is("ANIMKEYS", KEY) {
                keys = chunk.read(|n, file| {
                    let place = file.vector()?;
                    let turn = BoneRecord::read_turn(
                        file,
                        n.checked_rem(bones.len()).unwrap_or_default(),
                    )?;
                    Ok(BoneMatrix::turned(place, turn, Vec3::splat(1.0)))
                })?;
            } else {
                return Err(ModelError::Refused(chunk.unknown()));
            }
        }
        let poses = keys.chunks_exact(bones.len().max(1)).map(|pose| {
            let bones = places.iter();
            bones
                .map(|place| pose.get(*place).copied().unwrap_or_default())
                .collect()
        });
        Ok(Self {
            animations,
            poses: poses.collect(),
            keys: keys.len(),
        })
    }
}

impl Loader<'_> {
    pub(super) fn read_psk(&mut self, bytes: &[u8]) -> Result<AliasModel, ModelError> {
        let mesh = Mesh::read(bytes)?;
        let (skeleton, base) = mesh.skeleton()?;
        let vertices = mesh.vertices()?;
        let texture_places: Vec<_> = mesh.corners.iter().map(|corner| corner.texture).collect();
        let count = mesh.materials.len();
        let mut surfaces: Vec<Surface> = mesh
            .materials
            .iter()
            .enumerate()
            .map(|(index, material)| {
                let of_material = |face: &&Face| face.material.checked_rem(count) == Some(index);
                Surface {
                    triangles: (mesh.faces.iter().filter(of_material))
                        .map(|face| face.corners)
                        .collect(),
                    vertices: vertices.clone(),
                    texture_places: texture_places.clone(),
                    skins: vec![Skin {
                        name: super::shortened(material),
                        ..Skin::of_shader(material, RATE)
                    }],
                    ..Surface::new(self.name.as_bytes(), index)
                }
            })
            .collect();
        Surface::smooth(&mut surfaces);

        let mut model = AliasModel {
            surfaces,
            skeleton,
            ..AliasModel::default()
        };
        match self.read_moves(&mesh.bones) {
            Some(moves) => self.add_moves(&mut model, moves),
            None => {
                model.poses.push(base.clone());
                model.animations.push(Animation {
                    name: b"base".to_vec(),
                    space: BoneSpace::Absolute,
                    poses: vec![0],
                    repeats: Repeats::Loop,
                    rate: RATE,
                    ..Animation::default()
                });
            }
        }
        model.base = Some(base);
        model.flags = self.replaced_flags();
        self.read_events(&mut model);
        Ok(model)
    }

    /// The `.psa` file, when there is one that fits the bones.
    fn read_moves(&mut self, bones: &[BoneRecord]) -> Option<Moves> {
        let file = self.file(&[without_extension(self.name), ".psa"].concat())?;
        match Moves::read(&file, bones) {
            Ok(moves) => (!moves.animations.is_empty() && !moves.poses.is_empty()).then_some(moves),
            Err(ModelError::Refused(message)) => {
                self.say(message);
                None
            }
            Err(ModelError::Truncated) => None,
        }
    }

    /// The animations of a `.framegroups` file, or those that the `.psa` file has.
    fn add_moves(&mut self, model: &mut AliasModel, moves: Moves) {
        let count = moves.poses.len();
        let groups = self.framegroups().groups;
        model.animations = if groups.is_empty() {
            (moves.animations.into_iter())
                .map(|animation| Animation {
                    name: super::shortened(&animation.name),
                    poses: super::poses(animation.first, animation.count, count),
                    repeats: Repeats::Loop,
                    rate: animation.rate,
                    ..Animation::default()
                })
                .collect()
        } else {
            let mut animations = Vec::new();
            for (n, group) in groups.into_iter().enumerate() {
                if group.is_listed() {
                    self.warn_about(
                        "Mod_LoadPSKModel({}): framegroup[{?}] poses array not suppported",
                        n.to_string(),
                    );
                }
                let (first, length) = group.run();
                let first = usize::try_from(first).unwrap_or_default();
                let length = usize::try_from(length).unwrap_or_default();
                let poses = if first >= moves.keys {
                    vec![0]
                } else {
                    super::poses(first, length, count)
                };
                let mut animation = group.into_animation(poses);
                if animation.name.is_empty() {
                    animation.name = format!("frame_{n}").into_bytes();
                }
                animations.push(animation);
            }
            animations
        };
        model.poses = moves.poses;
    }
}
