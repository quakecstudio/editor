// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/com_mesh.c, Mod_LoadInterQuakeModel, Mod_ParseIQMMeshModel, IQM_FindExtension, IQM_ImportArray4Bone, IQM_ImportArrayF, Mod_CleanWeights, Mod_IQMString

//! Inter-Quake models (FTEMDL-11), with the parts that FTE adds to them.

use qs_units::{Bounds, Vec3};

use super::messages::{Message, ModelError, Severity};
use super::reading::{Bytes, Loader, bytes_at, record};
use super::side_files::Group;
use super::{
    AliasModel, Animation, Bone, BoneMatrix, BoneSpace, BoneVertex, Build, MAX_BONES, MOST_PLACES,
    ModelEvent, PULLS, Pose, Repeats, Room, Skin, SkinFrame, Surface, SurfaceId, Vertex, Vertices,
    int_as_float, shortened,
};
use crate::mdl::make::single;

/// Where the header is after `magic`.
const VERSION_AT: usize = 16;
/// The two versions: the first has turns of three parts, the second of four.
const VERSION_1: i32 = 1;
const VERSION_2: i32 = 2;
/// The sizes of the file's records.
const MESH: usize = 24;
const VERTEX_ARRAY: usize = 20;
const TRIANGLE: usize = 12;
const ANIMATION: usize = 20;
const BOUNDS: usize = 32;
const EXTENSION: usize = 16;
const WORD: usize = 4;
/// `IQM_LOOP`.
const LOOP: i32 = 1;
/// Poses in a second of an animation that does not have a rate, and pictures in a second of a
/// skin.
const RATE: f32 = 10.0;
/// The parts of a bone that may move: a place, a turn of three or four, and a size.
const PLACES: usize = 3;
const MOST_CHANNELS: usize = 10;
/// FTE's own parts of a file, and the sizes of their records.
const FTE_EVENT: &[u8] = b"FTE_EVENT";
const FTE_MESH: &[u8] = b"FTE_MESH";
const FTE_SKINS: &[u8] = b"FTE_SKINS";
const EVENT: usize = 16;
const MESH_MORE: usize = 28;
const SKIN_FRAME: usize = 8;
const SKIN: usize = 12;
/// A surface that is not one of a set.
const NO_SET: u16 = u16::MAX;
/// What weights add up to when they are left as they are.
const LEAST_SUM: f64 = 0.99;
const MOST_SUM: f64 = 1.01;

/// `iqmheader` after its magic.
struct Header {
    version: i32,
    size: i32,
    flags: u32,
    text: Part,
    meshes: Part,
    arrays: Part,
    vertices: usize,
    triangles_at: usize,
    joints: Part,
    poses: Part,
    animations: Part,
    frames: usize,
    channels: usize,
    frames_at: usize,
    bounds_at: usize,
    extensions: Part,
}

/// A list of records: how many, and where.
#[derive(Clone, Copy)]
struct Part {
    count: usize,
    at: usize,
}

impl Part {
    fn read(file: &mut Bytes<'_>) -> Result<Self, ModelError> {
        Ok(Self {
            count: file.size()?,
            at: file.size()?,
        })
    }
}

impl Header {
    fn read(bytes: &[u8]) -> Result<Self, ModelError> {
        let file = &mut bytes_at(bytes, VERSION_AT);
        let (version, size, flags) = (file.int()?, file.int()?, file.int()?.cast_unsigned());
        let (text, meshes) = (Part::read(file)?, Part::read(file)?);
        let (arrays, vertices, arrays_at) = (file.size()?, file.size()?, file.size()?);
        let (_triangles, triangles_at, _adjacency) = (file.int()?, file.size()?, file.int()?);
        let (joints, poses, animations) = (Part::read(file)?, Part::read(file)?, Part::read(file)?);
        let (frames, channels) = (file.size()?, file.size()?);
        let (frames_at, bounds_at) = (file.size()?, file.size()?);
        let _comment = Part::read(file)?;
        Ok(Self {
            version,
            size,
            flags,
            text,
            meshes,
            arrays: Part {
                count: arrays,
                at: arrays_at,
            },
            vertices,
            triangles_at,
            joints,
            poses,
            animations,
            frames,
            channels,
            frames_at,
            bounds_at,
            extensions: Part::read(file)?,
        })
    }
}

/// `iqmvertexarray`: something that each vertex has.
#[derive(Clone, Copy)]
struct VertexArray {
    format: i32,
    size: usize,
    at: usize,
}

/// What a vertex array has, by its `type`.
#[derive(Default)]
struct VertexArrays {
    places: Option<VertexArray>,
    texture_places: Option<VertexArray>,
    normals: Option<VertexArray>,
    bones: Option<VertexArray>,
    weights: Option<VertexArray>,
    colours: Option<VertexArray>,
}

/// The kinds of number of a vertex array.
mod format {
    pub(super) const BYTE: i32 = 0;
    pub(super) const UBYTE: i32 = 1;
    pub(super) const SHORT: i32 = 2;
    pub(super) const USHORT: i32 = 3;
    pub(super) const INT: i32 = 4;
    pub(super) const UINT: i32 = 5;
    pub(super) const FLOAT: i32 = 7;
    pub(super) const DOUBLE: i32 = 8;
    /// The largest of each kind, which stands for 1.
    pub(super) const MOST_BYTE: f64 = 127.0;
    pub(super) const MOST_UBYTE: f64 = 255.0;
    pub(super) const MOST_SHORT: f64 = 32767.0;
    pub(super) const MOST_USHORT: f64 = 65535.0;
    /// `(float)0x7fffffff` and `(float)0xffffffffu`.
    pub(super) const MOST_INT: f32 = 65_536.0 * 32_768.0;
    pub(super) const MOST_UINT: f32 = 65_536.0 * 65_536.0;
    /// The sizes of a `short` and a `double`.
    pub(super) const SHORT_SIZE: usize = 2;
    pub(super) const DOUBLE_SIZE: usize = 8;
}

impl VertexArray {
    /// The bytes of the `part`th number of a vertex.
    fn bytes<const N: usize>(&self, file: &[u8], n: usize, part: usize) -> Option<[u8; N]> {
        if self.at == 0 || part >= self.size {
            return None;
        }
        let number = n.saturating_mul(self.size).saturating_add(part);
        qs_bytes::read_array(file, record(self.at, number, N))
    }

    /// `IQM_ImportArrayF`: a number of a vertex. `None` for one that the file does not have.
    fn float(&self, file: &[u8], n: usize, part: usize) -> Option<f32> {
        use format::{
            BYTE, DOUBLE, FLOAT, INT, MOST_BYTE, MOST_INT, MOST_SHORT, MOST_UBYTE, MOST_UINT,
            MOST_USHORT, SHORT, UBYTE, UINT, USHORT,
        };
        let part_of = |number: f64, most: f64| single(number * (1.0 / most));
        Some(match self.format {
            BYTE => part_of(
                i8::from_le_bytes(self.bytes(file, n, part)?).into(),
                MOST_BYTE,
            ),
            UBYTE => part_of(
                u8::from_le_bytes(self.bytes(file, n, part)?).into(),
                MOST_UBYTE,
            ),
            SHORT => part_of(
                i16::from_le_bytes(self.bytes(file, n, part)?).into(),
                MOST_SHORT,
            ),
            USHORT => part_of(
                u16::from_le_bytes(self.bytes(file, n, part)?).into(),
                MOST_USHORT,
            ),
            INT => int_as_float(i32::from_le_bytes(self.bytes(file, n, part)?)) / MOST_INT,
            UINT => {
                let number = u32::from_le_bytes(self.bytes(file, n, part)?);
                single(f64::from(number)) / MOST_UINT
            }
            FLOAT => f32::from_le_bytes(self.bytes(file, n, part)?),
            DOUBLE => single(f64::from_le_bytes(self.bytes(file, n, part)?)),
            _ => return None,
        })
    }

    /// `IQM_ImportArray4Bone`: the number of a bone, 0 for one past the last.
    fn bone(&self, file: &[u8], n: usize, part: usize, bones: usize) -> usize {
        use format::{BYTE, INT, SHORT, UBYTE, UINT, USHORT};
        let number = match self.format {
            BYTE | UBYTE => self.bytes(file, n, part).map(|[byte]| u32::from(byte)),
            SHORT | USHORT => {
                (self.bytes(file, n, part)).map(|bytes| u32::from(u16::from_le_bytes(bytes)))
            }
            INT | UINT => self.bytes(file, n, part).map(u32::from_le_bytes),
            _ => None,
        };
        let number = number.and_then(|number| usize::try_from(number).ok());
        number.filter(|bone| *bone < bones).unwrap_or_default()
    }

    /// How many bytes one vertex has in the array.
    const fn stride(&self) -> usize {
        use format::{BYTE, DOUBLE, DOUBLE_SIZE, SHORT, SHORT_SIZE, UBYTE, USHORT};
        let number = match self.format {
            BYTE | UBYTE => 1,
            SHORT | USHORT => SHORT_SIZE,
            DOUBLE => DOUBLE_SIZE,
            _ => WORD,
        };
        number.saturating_mul(self.size)
    }
}

/// Numbers of a vertex, each `otherwise`'s where the file has none.
fn floats<const N: usize>(
    array: Option<VertexArray>,
    file: &[u8],
    n: usize,
    otherwise: [f32; N],
) -> [f32; N] {
    let mut numbers = otherwise;
    for (part, number) in numbers.iter_mut().enumerate() {
        let read = array.and_then(|array| array.float(file, n, part));
        *number = read.unwrap_or(*number);
    }
    numbers
}

/// A file that is read, and its header.
struct File<'a> {
    bytes: &'a [u8],
    header: Header,
}

impl<'a> File<'a> {
    fn read(bytes: &'a [u8]) -> Result<Self, ModelError> {
        let header = Header::read(bytes)?;
        if header.version != VERSION_1 && header.version != VERSION_2 {
            return Err(ModelError::plain("{}: unsupported IQM version"));
        }
        if usize::try_from(header.size) != Ok(bytes.len()) {
            return Err(ModelError::Refused(
                Message::new(Severity::Plain, "{}: size ({?})").about(format!(
                    "{} != {}",
                    header.size.cast_unsigned(),
                    bytes.len()
                )),
            ));
        }
        Ok(Self { bytes, header })
    }

    fn at(&self, part: Part, n: usize, size: usize) -> Bytes<'a> {
        bytes_at(self.bytes, record(part.at, n, size))
    }

    /// `Mod_IQMString`.
    fn string(&self, offset: usize) -> &'a [u8] {
        if offset >= self.header.text.count {
            return b"<BADSTRING>";
        }
        let start = self.header.text.at.saturating_add(offset);
        let text = self.bytes.get(start..).unwrap_or_default();
        text.split(|byte| *byte == 0).next().unwrap_or_default()
    }

    /// `IQM_FindExtension`: the bytes of a part that not every file has.
    fn extension(&self, wanted: &[u8]) -> Option<&'a [u8]> {
        let mut at = self.header.extensions.at;
        for _ in 0..self.header.extensions.count {
            let mut file = bytes_at(self.bytes.get(..at.checked_add(EXTENSION)?)?, at);
            let name = file.size().ok()?;
            let (size, data_at) = (file.size().ok()?, file.size().ok()?);
            let data = self.bytes.get(data_at..data_at.checked_add(size)?)?;
            if self.string(name).eq_ignore_ascii_case(wanted) {
                return Some(data);
            }
            at = file.size().ok()?;
        }
        None
    }

    /// Which bones a file may have, and what it lacks.
    fn check(&self, arrays: &VertexArrays) -> Result<Rig, ModelError> {
        let header = &self.header;
        let refuse = |text, word: String| {
            Err(ModelError::Refused(
                Message::new(Severity::Plain, text).about(word),
            ))
        };
        if header.vertices > 0 && (arrays.places.is_none() || arrays.texture_places.is_none()) {
            return Err(ModelError::plain("{} is missing vertex array data"));
        }
        let (joints, poses) = (header.joints.count, header.poses.count);
        let has_weights = arrays.bones.is_some() && arrays.weights.is_some();
        let rig = match header.meshes.count {
            0 => Rig::None,
            _ if has_weights => Rig::Weights,
            _ if header.frames != 0 || header.animations.count != 0 || joints != 0 => {
                return Err(ModelError::plain("{}: animated IQM lacks bone weights"));
            }
            _ => Rig::None,
        };
        if joints > MAX_BONES {
            let word = format!("{joints} joints, max supported is {MAX_BONES}");
            return refuse("{}: IQM has {?}.", word);
        }
        if poses > MAX_BONES {
            let word = format!("{joints} bones, max supported is {MAX_BONES}");
            return refuse("{}: IQM has {?}.", word);
        }
        if joints != 0 && poses != 0 && joints != poses {
            let word = format!("({joints} vs {poses})");
            return refuse("{}: IQM has mismatched joints {?}.", word);
        }
        if rig == Rig::Weights && joints == 0 {
            return Err(ModelError::plain("{}: mesh IQM has no joints."));
        }
        if header.frames != 0 && poses == 0 {
            return Err(ModelError::plain("{}: animated IQM has no poses."));
        }
        Ok(rig)
    }

    /// The bones, and where they are in the model. A file that is only animations has the parents
    /// of its bones and no more.
    fn read_bones(&self, model: &mut AliasModel) -> Result<Pose, ModelError> {
        let channels = self.channels();
        let mut relative = Pose::new();
        for n in 0..self.header.joints.count {
            let size = (channels.saturating_add(2)).saturating_mul(WORD);
            let mut file = self.at(self.header.joints, n, size);
            let name = self.string(file.size()?);
            model.skeleton.0.push(Bone::new(name, file.int()?, n));
            relative.push(placed_bone(&file.floats(channels)?));
        }
        if self.header.joints.count == 0 {
            for n in 0..self.header.poses.count {
                let parent = self.at(self.header.poses, n, self.pose_size()).int()?;
                model.skeleton.0.push(Bone::new(b"", parent, n));
            }
        }
        let base = model.skeleton.absolute(&relative, BoneSpace::Relative);
        model.skeleton.set_base(&base);
        Ok(base)
    }

    /// How many parts of a bone may move.
    const fn channels(&self) -> usize {
        if self.header.version == VERSION_1 {
            MOST_CHANNELS.saturating_sub(1)
        } else {
            MOST_CHANNELS
        }
    }

    /// The size of an `iqmpose1` or `iqmpose2`.
    const fn pose_size(&self) -> usize {
        self.channels().saturating_add(1).saturating_mul(2 * WORD)
    }

    /// The poses. Each part of a bone that moves is a number of the frame, times its scale, more
    /// than its least.
    fn read_poses(&self, loader: &mut Loader<'_>) -> Result<Vec<Pose>, ModelError> {
        let channels = self.channels();
        let mut bones = Vec::new();
        for n in 0..self.header.poses.count {
            let mut file = self.at(self.header.poses, n, self.pose_size());
            let (_parent, moved) = (file.int()?, file.int()?);
            let least = file.floats(channels)?;
            let scale = file.floats(channels)?;
            let parts = least.into_iter().zip(scale).enumerate();
            bones.push(
                parts
                    .map(|(n, (least, scale))| (least, (moved >> n & 1 != 0).then_some(scale)))
                    .collect::<Vec<_>>(),
            );
        }
        let moved = bones.iter().flatten().filter(|(_, scale)| scale.is_some());
        let moved = moved.count();
        if moved != self.header.channels && self.header.version == VERSION_1 {
            let text = "{}: Incorrect number of framechannels found";
            loader.say(Message::new(Severity::Plain, text));
        } else if moved != self.header.channels {
            let word = format!("({}, expected {moved})", self.header.channels);
            loader.say(
                Message::new(
                    Severity::Plain,
                    "{}: Incorrect number of framechannels found {?}",
                )
                .about(word),
            );
            return Ok(Vec::new());
        }
        let mut file = bytes_at(self.bytes, self.header.frames_at);
        let mut poses = Vec::new();
        if bones.is_empty() {
            return Ok(poses);
        }
        if self.header.frames.saturating_mul(bones.len()) > MOST_PLACES {
            return Err(ModelError::error("{} has too many poses"));
        }
        for _ in 0..self.header.frames {
            let mut pose = Pose::new();
            for bone in &bones {
                let mut numbers = Vec::with_capacity(channels);
                for (least, scale) in bone {
                    let moved = match scale {
                        Some(scale) => f32::from(file.ushort()?) * scale,
                        None => 0.0,
                    };
                    numbers.push(least + moved);
                }
                pose.push(placed_bone(&numbers));
            }
            poses.push(pose);
        }
        Ok(poses)
    }

    /// The vertices of the whole file, as every mesh shares them.
    fn read_vertices(&self, arrays: &VertexArrays, rig: Rig) -> Result<AllVertices, ModelError> {
        const PLACE: [f32; 3] = [0.0; 3];
        const NORMAL: [f32; 3] = [1.0; 3];
        const COLOUR: [f32; 4] = [1.0; 4];
        let count = self.header.vertices;
        for array in arrays.all() {
            let length = array.stride().checked_mul(count);
            let end = length.and_then(|length| array.at.checked_add(length));
            if end.is_none_or(|end| end > self.bytes.len()) {
                return Err(ModelError::Truncated);
            }
        }
        let bones = MAX_BONES.min(self.header.joints.count);
        let mut all = AllVertices::default();
        for n in 0..count {
            let vertex = Vertex {
                place: Vec3::from(floats(arrays.places, self.bytes, n, PLACE)),
                normal: Vec3::from(floats(arrays.normals, self.bytes, n, NORMAL)),
            };
            let mut vertex = BoneVertex {
                vertex,
                ..BoneVertex::default()
            };
            if let (Rig::Weights, Some(array)) = (rig, arrays.bones) {
                for (part, bone) in vertex.bones.iter_mut().enumerate() {
                    *bone = array.bone(self.bytes, n, part, bones);
                }
                vertex.weights = floats(arrays.weights, self.bytes, n, [0.0; PULLS]);
                vertex.clean_weights();
            }
            all.vertices.push(vertex);
            let texture = floats(arrays.texture_places, self.bytes, n, [0.0; 2]);
            all.texture_places.push(texture);
            if arrays.colours.is_some() {
                all.colours
                    .push(floats(arrays.colours, self.bytes, n, COLOUR));
            }
        }
        Ok(all)
    }

    /// `FTE_SKINS`: how many skins each mesh has, the pictures of all skins, then the skins.
    fn read_skins(&self) -> Result<Vec<Vec<Skin>>, ModelError> {
        let meshes = self.header.meshes.count;
        let Some(part) = self.extension(FTE_SKINS) else {
            return Ok(Vec::new());
        };
        let mut file = bytes_at(part, 0);
        let (frames, skins) = match (file.size(), file.size()) {
            (Ok(frames), Ok(skins)) => (frames, skins),
            _ => return Ok(Vec::new()),
        };
        let counts_at = file.pos();
        let frames_at = record(counts_at, meshes, WORD);
        let skins_at = record(frames_at, frames, SKIN_FRAME);
        if part.len() != record(skins_at, skins, SKIN) {
            return Ok(Vec::new());
        }
        let mut next = 0_usize;
        let mut all = Vec::new();
        for mesh in 0..meshes {
            let count = bytes_at(part, record(counts_at, mesh, WORD)).size()?;
            let mut skins = Vec::new();
            for n in 0..count {
                let mut file = bytes_at(part, record(skins_at, next, SKIN));
                next = next.saturating_add(1);
                let (first, length, interval) = (file.size()?, file.size()?, file.float()?);
                let frames = (0..length).map(|n| {
                    let at = record(frames_at, first.saturating_add(n), SKIN_FRAME);
                    let mut file = bytes_at(part, at);
                    let (material, script) = (file.size()?, file.size()?);
                    let has_script = script != 0 && script < self.header.text.count;
                    Ok(SkinFrame {
                        shader: shortened(self.string(material)),
                        script: if has_script {
                            self.string(script).to_vec()
                        } else {
                            Vec::new()
                        },
                    })
                });
                skins.push(Skin {
                    name: n.to_string().into_bytes(),
                    frames: frames.collect::<Result<_, ModelError>>()?,
                    speed: single(1.0 / f64::from(interval)),
                });
            }
            all.push(skins);
        }
        Ok(all)
    }

    /// `FTE_EVENT`: the events of the file's own animations.
    fn read_events(&self, model: &mut AliasModel) -> Result<(), ModelError> {
        let Some(events) = self.extension(FTE_EVENT) else {
            return Ok(());
        };
        let (events, []) = events.as_chunks::<EVENT>() else {
            return Ok(());
        };
        for event in events {
            let mut bytes = bytes_at(event, 0);
            let animation = bytes.size()?;
            let event = ModelEvent {
                time: bytes.float()?,
                code: bytes.int()?,
                data: self.string(bytes.size()?).to_vec(),
            };
            if let Some(animation) = model.animations.get_mut(animation) {
                animation.add_event(event);
            }
        }
        Ok(())
    }

    /// The box of every frame, or of the vertices when the file has none for its frames.
    fn bounds(&self, all: &AllVertices) -> Result<Bounds, ModelError> {
        let header = &self.header;
        let mut corners = Vec::new();
        if header.bounds_at == 0 || header.frames == 0 {
            corners.extend(all.vertices.iter().map(|vertex| vertex.vertex.place));
        } else {
            for n in 0..header.frames {
                let mut bytes = bytes_at(self.bytes, record(header.bounds_at, n, BOUNDS));
                corners.extend([bytes.vector()?, bytes.vector()?]);
            }
        }
        Ok(Bounds::around(&corners).unwrap_or_default())
    }
}

/// The vertices of a file.
#[derive(Default)]
struct AllVertices {
    vertices: Vec<BoneVertex>,
    texture_places: Vec<[f32; 2]>,
    colours: Vec<[f32; 4]>,
}

/// Whether the vertices of a model are pulled by bones.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rig {
    None,
    Weights,
}

impl VertexArrays {
    fn read(file: &File<'_>, loader: &mut Loader<'_>) -> Result<Self, ModelError> {
        let mut arrays = Self::default();
        for n in 0..file.header.arrays.count {
            let mut bytes = file.at(file.header.arrays, n, VERTEX_ARRAY);
            let (kind, _flags, format) = (bytes.int()?, bytes.int()?, bytes.int()?);
            let (size, at) = (bytes.size()?, bytes.size()?);
            let array = Some(VertexArray { format, size, at }).filter(|array| array.at != 0);
            match kind {
                0 => arrays.places = array,
                1 => arrays.texture_places = array,
                2 => arrays.normals = array,
                // Which way the picture lies, which is told from the places on it instead.
                3 if format == format::FLOAT && size == PULLS => {}
                4 => arrays.bones = array,
                5 => arrays.weights = array,
                6 => arrays.colours = array,
                _ => loader.say(
                    Message::new(Severity::Plain, "Unrecognised iqm info ({?})")
                        .about(format!("type={kind}, fmt={format}, size={size}")),
                ),
            }
        }
        Ok(arrays)
    }

    fn all(&self) -> impl Iterator<Item = VertexArray> {
        let Self {
            places,
            texture_places,
            normals,
            bones,
            weights,
            colours,
        } = self;
        [places, texture_places, normals, bones, weights, colours]
            .map(|array| *array)
            .into_iter()
            .flatten()
    }
}

impl BoneVertex {
    /// `Mod_CleanWeights`: weights that add up to 1, with none of 0 before another. One bone pulls
    /// a vertex that has no weights.
    fn clean_weights(&mut self) {
        let sum = self.weights.iter().fold(0.0, |sum, weight| sum + weight);
        if sum == 0.0 {
            self.weights = [1.0, 0.0, 0.0, 0.0];
        } else if f64::from(sum) < LEAST_SUM || f64::from(sum) > MOST_SUM {
            self.weights = self.weights.map(|weight| weight * (1.0 / sum));
        }
        let mut pulls: Vec<_> = self.weights.into_iter().zip(self.bones).collect();
        pulls.sort_by_key(|(weight, _)| *weight == 0.0);
        for ((weight, bone), (from, other)) in
            (self.weights.iter_mut().zip(&mut self.bones)).zip(pulls)
        {
            (*weight, *bone) = (from, other);
        }
    }
}

/// A bone from its place, its turn and its size.
fn placed_bone(parts: &[f32]) -> BoneMatrix {
    let three = |from: usize| {
        let part = |n: usize| {
            parts
                .get(from.saturating_add(n))
                .copied()
                .unwrap_or_default()
        };
        Vec3::new(part(0), part(1), part(2))
    };
    let (place, size) = (three(0), three(parts.len().saturating_sub(PLACES)));
    let turn = three(PLACES);
    if parts.len() < MOST_CHANNELS {
        return BoneMatrix::turned_by_three(place, turn, size);
    }
    let [x, y, z] = turn.get();
    let w = parts.get(2 * PLACES).copied().unwrap_or_default();
    BoneMatrix::turned(place, [x, y, z, w], size)
}

impl Loader<'_> {
    pub(super) fn read_iqm(&mut self, bytes: &[u8]) -> Result<AliasModel, ModelError> {
        let file = File::read(bytes)?;
        let arrays = VertexArrays::read(&file, self)?;
        let rig = file.check(&arrays)?;
        let mut model = AliasModel {
            flags: file.header.flags,
            build: match rig {
                Rig::None => Build::Fixed,
                Rig::Weights => Build::Moving,
            },
            ..AliasModel::default()
        };
        let base = file.read_bones(&mut model)?;
        model.poses = file.read_poses(self)?;
        self.add_iqm_animations(&mut model, &file, base, rig)?;

        let all = file.read_vertices(&arrays, rig)?;
        model.bounds = file.bounds(&all)?;
        self.add_iqm_surfaces(&mut model, &file, &all)?;
        if arrays.normals.is_none() {
            for surface in &mut model.surfaces {
                Surface::smooth(core::slice::from_mut(surface));
            }
        }
        self.read_events(&mut model);
        Ok(model)
    }

    /// The animations of a `.framegroups` file, or the file's own with their events, or the base
    /// pose alone.
    fn add_iqm_animations(
        &mut self,
        model: &mut AliasModel,
        file: &File<'_>,
        base: Pose,
        rig: Rig,
    ) -> Result<(), ModelError> {
        // The base pose is after the others. It is told from the model.
        let count = model.poses.len();
        model.poses.push(base);
        let mut room = Room::new();
        let over_0 = |rate: f32| if rate <= 0.0 { RATE } else { rate };
        let in_base = |animation: Animation| Animation {
            space: BoneSpace::Absolute,
            poses: vec![count],
            ..animation
        };
        for (n, group) in self.framegroups().groups.into_iter().enumerate() {
            if group.is_listed() {
                self.warn_about(
                    "Mod_ParseIQMMeshModel({}): framegroup[{?}] poses array not suppported",
                    n.to_string(),
                );
            }
            let (first, length) = group.run();
            let first = usize::try_from(first).unwrap_or(usize::MAX);
            let length = usize::try_from(length).unwrap_or_default();
            let group = Group {
                rate: over_0(group.rate),
                ..group
            };
            let animation = group.into_animation(room.take(super::poses(first, length, count)));
            model.animations.push(if first >= count {
                in_base(animation)
            } else {
                animation
            });
        }
        if model.animations.is_empty() && file.header.animations.count != 0 {
            for n in 0..file.header.animations.count {
                let mut bytes = file.at(file.header.animations, n, ANIMATION);
                let name = shortened(file.string(bytes.size()?));
                let (first, length) = (bytes.size()?, bytes.size()?);
                let (rate, flags) = (bytes.float()?, bytes.int()?);
                let animation = Animation {
                    name,
                    poses: room.take(super::poses(first, length, count)),
                    repeats: Repeats::from(flags & LOOP != 0),
                    rate: over_0(rate),
                    ..Animation::default()
                };
                model.animations.push(if first >= count {
                    in_base(animation)
                } else {
                    animation
                });
            }
            file.read_events(model)?;
        }
        if model.animations.is_empty() && rig == Rig::Weights {
            model.animations.push(in_base(Animation {
                name: b"base".to_vec(),
                repeats: Repeats::Loop,
                rate: RATE,
                ..Animation::default()
            }));
        }
        Ok(())
    }

    fn add_iqm_surfaces(
        &mut self,
        model: &mut AliasModel,
        file: &File<'_>,
        all: &AllVertices,
    ) -> Result<(), ModelError> {
        let meshes = file.header.meshes;
        let more = file.extension(FTE_MESH);
        let more = more.filter(|part| Some(part.len()) == meshes.count.checked_mul(MESH_MORE));
        let mut skins = file.read_skins()?.into_iter();
        for index in 0..meshes.count {
            let mut bytes = file.at(meshes, index, MESH);
            let (name, material) = (bytes.size()?, bytes.size()?);
            let material = file.string(material);
            let (first, vertices) = (bytes.size()?, bytes.size()?);
            let (first_triangle, triangles) = (bytes.size()?, bytes.size()?);
            let mine = first..first.saturating_add(vertices);
            let mut surface = Surface {
                vertices: Vertices::OnBones(part_of(&all.vertices, &mine)?),
                texture_places: part_of(&all.texture_places, &mine)?,
                ..Surface::new(file.string(name), index)
            };
            if !all.colours.is_empty() {
                surface.colours = part_of(&all.colours, &mine)?;
            }
            for n in 0..triangles {
                let at = record(file.header.triangles_at, first_triangle, TRIANGLE);
                let mut bytes = bytes_at(file.bytes, record(at, n, TRIANGLE));
                let corners = [bytes.size()?, bytes.size()?, bytes.size()?];
                let corners = corners.map(|corner| corner.wrapping_sub(first));
                if corners.iter().all(|corner| *corner < vertices) {
                    surface.triangles.push(corners);
                }
            }
            let dropped = triangles.saturating_sub(surface.triangles.len());
            if dropped != 0 {
                let name = String::from_utf8_lossy(&surface.name);
                let material = String::from_utf8_lossy(material);
                let word = format!("({name}|{material}): Dropped {dropped} of {triangles}");
                self.say(
                    Message::new(Severity::Plain, "{}{?} triangles due to index size limit")
                        .about(word),
                );
            }
            surface.skins = skins.next().unwrap_or_default();
            if surface.skins.is_empty() {
                let mut skin = Skin::of_shader(material, RATE);
                skin.name = b"0".to_vec();
                surface.skins.push(skin);
            }
            if let Some(more) = more {
                surface.read_more(&mut bytes_at(more, record(0, index, MESH_MORE)))?;
            }
            model.surfaces.push(surface);
        }
        Ok(())
    }
}

impl Surface {
    /// `iqmext_fte_mesh`: what a surface is made of, and when it is seen.
    fn read_more(&mut self, file: &mut Bytes<'_>) -> Result<(), ModelError> {
        let mut number = || Ok(file.int()?.cast_unsigned());
        self.contents = number()?;
        self.flags = number()?;
        self.id = SurfaceId(number()?);
        // FTE keeps the low half of the number.
        let [low, high, ..] = number()?.to_le_bytes();
        self.set = Some(u16::from_le_bytes([low, high])).filter(|set| *set != NO_SET);
        self.choice = number()?;
        self.distances = [file.float()?, file.float()?];
        Ok(())
    }
}

/// Part of what the vertices of a file have.
fn part_of<T: Clone>(all: &[T], part: &core::ops::Range<usize>) -> Result<Vec<T>, ModelError> {
    all.get(part.clone())
        .map(<[T]>::to_vec)
        .ok_or(ModelError::Truncated)
}
