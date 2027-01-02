// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/com_mesh.c, Mod_LoadQ1Model, Q1MDL_LoadPose, Q1MDL_LoadPoseQF16, Q1MDL_LoadFrameGroup, Q1MDL_LoadSkins_SV

//! Quake's models and those made from its format (FTEMDL-6): Hexen II's, those of Quake's test
//! release, and QuakeForge's with finer places.

use qs_units::{Bounds, Vec3};

use super::messages::ModelError;
use super::reading::{Bytes, Loader, bytes_at};
use super::{
    AliasModel, Animation, CORNERS, Repeats, Skin, Surface, Vertex, Vertices, int_as_float,
};
use crate::mdl::make::single;
use crate::mdl::{
    MDL_FRAME_NAME_SIZE, MDL_FRAME_SINGLE, MDL_H2_VERSION, MDL_SKIN_SINGLE, MDL_VERSION,
    MDL_VERTEX_NORMALS,
};

/// `QTESTALIAS_VERSION`.
const TEST_VERSION: i32 = 3;
/// Where `scale` is in the header, after `ident` and `version`.
const SCALE_AT: usize = 8;
/// `boundingradius` and `eyeposition`, which nothing here reads.
const RADIUS_AND_EYE: usize = 16;
/// The group type, and `ALIAS_GROUP_SWAPPED`: the same with its bytes in the other order.
const GROUP: i32 = 1;
const GROUP_SWAPPED: i32 = 0x0100_0000;
/// The fewest vertices.
const FEWEST_VERTICES: i32 = 3;
/// The seconds of a pose whose group has 0 or less.
const USUAL_INTERVAL: f64 = 0.1;
/// Poses in a second of a group without poses.
const EMPTY_GROUP_RATE: f32 = 10.0;
/// The sizes of a `dtrivertx_t` and of the two that are a frame's box.
const PACKED: usize = 4;
const BOX: usize = 8;
/// Of what a place's low byte is a part.
const LOW_PARTS: f64 = 256.0;
/// What moves a picture's place to the middle of its dot, and half a picture.
const HALF: f32 = 0.5;
/// Hexen II's `models/sflesh*`, which bleeds as a spider: FTE's flag for that is not a rocket's.
const SPIDER_FLESH: &str = "models/sflesh";
const ROCKET: u32 = 1;
const SPIDER_BLOOD: u32 = 1 << 31;

/// Which kind of file it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Usual,
    /// Quake's test release: frames have no names, and the header has no flags.
    Test,
    /// QuakeForge's: each pose is followed by the low bytes of its places.
    Fine,
    /// Raven's: a triangle's places on the picture are not its vertices.
    Raven,
}

/// The parts of the header that are used.
struct Header {
    scale: [f32; 3],
    origin: [f32; 3],
    skins: usize,
    width: i32,
    height: i32,
    vertices: usize,
    triangles: usize,
    frames: usize,
    flags: u32,
    skin_places: usize,
}

impl Header {
    fn read(file: &mut Bytes<'_>, kind: Kind) -> Result<Self, ModelError> {
        let scale = file.vector()?.get();
        let origin = file.vector()?.get();
        file.take(RADIUS_AND_EYE)?;
        let [skins, width, height, vertices, triangles, frames] = [
            file.int()?,
            file.int()?,
            file.int()?,
            file.int()?,
            file.int()?,
            file.int()?,
        ];
        if frames < 1
            || skins < 1
            || triangles < 1
            || vertices < FEWEST_VERTICES
            || height < 1
            || width < 1
        {
            return Err(ModelError::error("Model {} has an invalid quantity"));
        }
        let _synctype = file.int()?;
        let mut header = Self {
            scale,
            origin,
            skins: count(skins)?,
            width,
            height,
            vertices: count(vertices)?,
            triangles: count(triangles)?,
            frames: count(frames)?,
            flags: 0,
            skin_places: count(vertices)?,
        };
        if kind != Kind::Test {
            header.flags = file.int()?.cast_unsigned();
            let _size = file.float()?;
        }
        if kind == Kind::Raven {
            header.skin_places = file.size()?;
        }
        Ok(header)
    }

    /// A place of a vertex, from its bytes.
    fn place(&self, packed: [f32; 3]) -> Vec3 {
        let mut place = self.origin;
        for ((place, scale), packed) in place.iter_mut().zip(self.scale).zip(packed) {
            *place += packed * scale;
        }
        Vec3::from(place)
    }

    /// `s` and `t` as parts of the picture.
    fn on_picture(&self, place: &SkinPlace) -> [f32; 2] {
        let part = |at: i32, size: i32| (int_as_float(at) + HALF) / int_as_float(size);
        [part(place.s, self.width), part(place.t, self.height)]
    }

    /// `Q1MDL_LoadSkins_SV`: what a skin has, without its pictures.
    fn skip_skin(&self, file: &mut Bytes<'_>) -> Result<Skin, ModelError> {
        let size = count(self.width)?
            .checked_mul(count(self.height)?)
            .ok_or(ModelError::Truncated)?;
        if file.int()? == MDL_SKIN_SINGLE {
            file.take(size)?;
        } else {
            for _ in 0..file.size()? {
                // The time of one picture and then all pictures are the same bytes in another order.
                file.float()?;
                file.take(size)?;
            }
        }
        Ok(Skin::default())
    }

    /// The vertices of Quake's triangles. A vertex on the seam is two: a triangle on the back has the
    /// one that is half a picture further.
    fn quakes_corners(
        &self,
        file: &mut Bytes<'_>,
        skin_places: &[SkinPlace],
    ) -> Result<SplitVertices, ModelError> {
        let mut vertices: Vec<usize> = (0..self.vertices).collect();
        let mut texture_places: Vec<_> = skin_places
            .iter()
            .map(|place| self.on_picture(place))
            .collect();
        let mut on_back = vertices.clone();
        for (n, (place, back)) in skin_places.iter().zip(&mut on_back).enumerate() {
            if place.is_on_seam {
                *back = vertices.len();
                vertices.push(n);
                let [s, t] = self.on_picture(place);
                texture_places.push([s + HALF, t]);
            }
        }
        let mut triangles = Vec::new();
        for _ in 0..self.triangles {
            let is_on_front = file.int()? != 0;
            let corners = [file.int()?, file.int()?, file.int()?]
                .map(|corner| usize::try_from(corner).unwrap_or(usize::MAX));
            let is_whole = corners.iter().all(|corner| *corner < self.vertices);
            let corners = if is_whole { corners } else { [0; CORNERS] };
            triangles.push(if is_on_front {
                corners
            } else {
                corners.map(|corner| on_back.get(corner).copied().unwrap_or_default())
            });
        }
        Ok(SplitVertices {
            triangles,
            vertices,
            texture_places,
        })
    }

    /// The vertices of Raven's triangles: one for each pair of a vertex and a place on the picture.
    fn ravens_corners(
        &self,
        file: &mut Bytes<'_>,
        skin_places: &[SkinPlace],
    ) -> Result<SplitVertices, ModelError> {
        let mut known = std::collections::HashMap::new();
        let mut corners = SplitVertices {
            triangles: Vec::new(),
            vertices: Vec::new(),
            texture_places: Vec::new(),
        };
        for _ in 0..self.triangles {
            let is_on_front = file.int()? != 0;
            let vertices = [file.ushort()?, file.ushort()?, file.ushort()?].map(usize::from);
            let places = [file.ushort()?, file.ushort()?, file.ushort()?].map(usize::from);
            let mut triangle = [0; CORNERS];
            for ((corner, vertex), place) in triangle.iter_mut().zip(vertices).zip(places) {
                let on_skin = skin_places.get(place).ok_or(ModelError::Truncated)?;
                let is_further = on_skin.is_on_seam && !is_on_front;
                *corner = *known.entry((vertex, place, is_further)).or_insert_with(|| {
                    let [s, t] = self.on_picture(on_skin);
                    let s = if is_further { s + HALF } else { s };
                    corners.texture_places.push([s, t]);
                    corners.vertices.push(vertex);
                    corners.vertices.len().saturating_sub(1)
                });
            }
            corners.triangles.push(triangle);
        }
        Ok(corners)
    }
}

/// `dstvert_t`: a vertex's place on the picture.
struct SkinPlace {
    is_on_seam: bool,
    s: i32,
    t: i32,
}

/// The vertices that a surface makes of the file's: for each, the one of the file it is.
struct SplitVertices {
    triangles: Vec<[usize; CORNERS]>,
    vertices: Vec<usize>,
    texture_places: Vec<[f32; 2]>,
}

impl Loader<'_> {
    pub(super) fn read_quake(&mut self, bytes: &[u8]) -> Result<AliasModel, ModelError> {
        let version = bytes_at(bytes, PACKED).int()?;
        let is_fine = bytes.starts_with(b"MD16");
        let kind = match version {
            TEST_VERSION if !is_fine => Kind::Test,
            MDL_H2_VERSION if !is_fine => Kind::Raven,
            MDL_VERSION if is_fine => Kind::Fine,
            MDL_VERSION => Kind::Usual,
            other => {
                return Err(ModelError::error_about(
                    "{} has wrong version number ({?} should be 6)",
                    other.to_string(),
                ));
            }
        };
        let mut file = bytes_at(bytes, SCALE_AT);
        let header = Header::read(&mut file, kind)?;
        let mut surface = Surface::new(self.name.as_bytes(), 0);
        for _ in 0..header.skins {
            surface.skins.push(header.skip_skin(&mut file)?);
        }
        let skin_places = (0..header.skin_places)
            .map(|_| {
                Ok(SkinPlace {
                    is_on_seam: file.int()? != 0,
                    s: file.int()?,
                    t: file.int()?,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let corners = match kind {
            Kind::Raven => header.ravens_corners(&mut file, &skin_places)?,
            Kind::Usual | Kind::Test | Kind::Fine => {
                header.quakes_corners(&mut file, &skin_places)?
            }
        };
        let mut frames = Frames {
            header: &header,
            kind,
            corners: &corners.vertices,
            poses: Vec::new(),
        };
        let animations = (0..header.frames)
            .map(|_| frames.animation(&mut file))
            .collect::<Result<Vec<_>, _>>()?;
        let poses = frames.poses;
        // FTE looks at the poses of the first animation as many times as there are animations.
        let first = animations.first().map_or(0, |first| first.poses.len());
        let places: Vec<Vec3> = poses
            .iter()
            .take(first)
            .flatten()
            .map(|vertex: &Vertex| vertex.place)
            .collect();
        surface.triangles = corners.triangles;
        surface.texture_places = corners.texture_places;
        surface.vertices = Vertices::Posed(poses);
        let mut model = AliasModel {
            surfaces: vec![surface],
            animations,
            flags: header.flags,
            bounds: Bounds::around(&places).unwrap_or_default(),
            ..AliasModel::default()
        };
        self.regroup(&mut model);
        self.read_events(&mut model);
        if model.flags == ROCKET && self.name.starts_with(SPIDER_FLESH) {
            model.flags = SPIDER_BLOOD;
        }
        Ok(model)
    }
}

/// A count that is known to be over 0.
fn count(number: i32) -> Result<usize, ModelError> {
    usize::try_from(number).map_err(|_| ModelError::Truncated)
}

/// The poses of a file as they are read.
struct Frames<'a> {
    header: &'a Header,
    kind: Kind,
    corners: &'a [usize],
    poses: Vec<Vec<Vertex>>,
}

impl Frames<'_> {
    /// `Q1MDL_LoadFrameGroup`: one entry of the file's frames.
    fn animation(&mut self, file: &mut Bytes<'_>) -> Result<Animation, ModelError> {
        match file.int()? {
            MDL_FRAME_SINGLE => {
                let (name, pose) = self.pose(file)?;
                Ok(Animation {
                    name,
                    poses: vec![pose],
                    ..Animation::default()
                })
            }
            GROUP | GROUP_SWAPPED => {
                let count = file.size()?;
                file.take(BOX)?;
                let intervals = file.floats(count)?;
                let rate = intervals.first().map_or(EMPTY_GROUP_RATE, |interval| {
                    let interval = if *interval <= 0.0 {
                        single(USUAL_INTERVAL)
                    } else {
                        *interval
                    };
                    1.0 / interval
                });
                let mut animation = Animation {
                    repeats: Repeats::Loop,
                    rate,
                    ..Animation::default()
                };
                for n in 0..count {
                    let (name, pose) = self.pose(file)?;
                    if n == 0 {
                        animation.name = name;
                    }
                    animation.poses.push(pose);
                }
                Ok(animation)
            }
            _ => Err(ModelError::error("Bad frame type in {}")),
        }
    }

    /// A pose and its name.
    fn pose(&mut self, file: &mut Bytes<'_>) -> Result<(Vec<u8>, usize), ModelError> {
        file.take(BOX)?;
        let name = match self.kind {
            Kind::Test => Vec::new(),
            Kind::Usual | Kind::Fine | Kind::Raven => file.name(MDL_FRAME_NAME_SIZE)?,
        };
        let size = self.header.vertices.saturating_mul(PACKED);
        let high = file.take(size)?;
        let low = match self.kind {
            Kind::Fine => Some(file.take(size)?),
            Kind::Usual | Kind::Test | Kind::Raven => None,
        };
        let mut vertices = Vec::with_capacity(self.corners.len());
        for corner in self.corners {
            let packed = packed_vertex(high, *corner)?;
            let mut place = self.header.place(packed.place);
            if let Some(low) = low {
                let low = packed_vertex(low, *corner)?.place;
                let finer = self
                    .header
                    .scale
                    .map(|scale| single(f64::from(scale) * (1.0 / LOW_PARTS)));
                place += Vec3::from(low).mul_each(Vec3::from(finer));
            }
            vertices.push(Vertex {
                place,
                normal: packed.normal,
            });
        }
        self.poses.push(vertices);
        Ok((name, self.poses.len().saturating_sub(1)))
    }
}

/// `dtrivertx_t`: a vertex in four bytes.
pub(super) struct PackedVertex {
    pub(super) place: [f32; 3],
    pub(super) normal: Vec3,
}

/// The `n`th of a list of packed vertices.
pub(super) fn packed_vertex(list: &[u8], n: usize) -> Result<PackedVertex, ModelError> {
    let at = n.saturating_mul(PACKED);
    let [x, y, z, normal] = qs_bytes::read_array(list, at).ok_or(ModelError::Truncated)?;
    let normal = MDL_VERTEX_NORMALS.get(usize::from(normal));
    Ok(PackedVertex {
        place: [x, y, z].map(f32::from),
        normal: normal.copied().map_or_default(Vec3::from),
    })
}
