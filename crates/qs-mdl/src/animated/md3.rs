// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/com_mesh.c, Mod_LoadQ3Model, Mod_LoadQ3ModelLod

//! Quake III's models (FTEMDL-8).

use core::f64::consts::PI;

use qs_units::{Bounds, Vec3};

use super::messages::ModelError;
use super::reading::{Loader, bytes_at, extension, record};
use super::{AliasModel, Animation, BoneMatrix, CORNERS, Skin, Surface, Tag, Vertex, Vertices};
use crate::mdl::make::single;

/// Where `flags` is in the header, after `ident`, `version` and `name`.
const FLAGS_AT: usize = 72;
/// `char name[64]`, which every part has.
const NAME: usize = 64;
/// The size of an `md3tag_t`, an `md3Shader_t`, an `md3St_t`, an `md3Triangle_t` and an
/// `md3XyzNormal_t`.
const TAG: usize = 112;
const SHADER: usize = 68;
const TEXTURE_PLACE: usize = 8;
const TRIANGLE: usize = 12;
const VERTEX: usize = 8;
/// How many parts of a unit a place is counted in.
const PLACE_PARTS: f32 = 64.0;
/// How many parts of a turn an angle is counted in.
const TURN_PARTS: f64 = 255.0;
/// `ident` of a surface.
const IDENT: &[u8] = b"IDP3";

/// `md3Header_t` from its flags on.
struct Header {
    flags: u32,
    frames: usize,
    tags: usize,
    surfaces: usize,
    tags_at: usize,
    surfaces_at: usize,
}

impl Header {
    fn read(bytes: &[u8]) -> Result<Self, ModelError> {
        let mut file = bytes_at(bytes, FLAGS_AT);
        let flags = file.int()?.cast_unsigned();
        let (frames, tags, surfaces) = (file.size()?, file.size()?, file.size()?);
        let (_skins, _frames_at) = (file.int()?, file.int()?);
        // Each frame has a box in the file.
        if frames > bytes.len() {
            return Err(ModelError::Truncated);
        }
        Ok(Self {
            flags,
            frames,
            tags,
            surfaces,
            tags_at: file.size()?,
            surfaces_at: file.size()?,
        })
    }

    /// `md3tag_t`: each frame has every tag.
    fn read_tags(&self, bytes: &[u8]) -> Result<Vec<Tag>, ModelError> {
        let mut tags = Vec::new();
        for tag in 0..self.tags {
            let mut all = Tag::default();
            for frame in 0..self.frames {
                let n = frame.saturating_mul(self.tags).saturating_add(tag);
                let mut file = bytes_at(bytes, record(self.tags_at, n, TAG));
                let name = file.name(NAME)?;
                if frame == 0 {
                    all.name = name;
                }
                let [x, y, z] = file.vector()?.get();
                let mut row = |place: f32| {
                    let [a, b, c] = file.vector()?.get();
                    Ok([a, b, c, place])
                };
                all.frames.push(BoneMatrix([row(x)?, row(y)?, row(z)?]));
            }
            tags.push(all);
        }
        Ok(tags)
    }
}

impl Loader<'_> {
    pub(super) fn read_md3(&mut self, bytes: &[u8]) -> Result<AliasModel, ModelError> {
        let header = Header::read(bytes)?;
        let mut model = AliasModel {
            surfaces: self.md3_surfaces(bytes, &header)?,
            tags: header.read_tags(bytes)?,
            ..AliasModel::default()
        };
        let first = model.surfaces.first().map(|surface| &surface.vertices);
        let poses = first.map_or(0, Vertices::pose_count);
        if !model.surfaces.is_empty() {
            model.animations = self.md3_animations(poses, header.frames);
        }
        self.add_far_surfaces(&mut model.surfaces)?;

        let places: Vec<Vec3> = model.surfaces.iter().flat_map(Surface::places).collect();
        model.bounds = Bounds::around(&places).unwrap_or_default();
        model.flags = match header.flags {
            0 => self.replaced_flags(),
            flags => flags,
        };
        self.read_events(&mut model);
        Ok(model)
    }

    /// The animations of a `.framegroups` file, or each pose as one.
    fn md3_animations(&self, poses: usize, frames: usize) -> Vec<Animation> {
        let groups = self.framegroups().groups;
        if groups.is_empty() {
            return (0..frames)
                .map(|n| Animation {
                    name: format!("frame{n}").into_bytes(),
                    poses: vec![n],
                    rate: 1.0,
                    ..Animation::default()
                })
                .collect();
        }
        groups
            .into_iter()
            .map(|group| {
                let chosen = group.poses_of(poses);
                group.into_animation(chosen)
            })
            .collect()
    }

    /// The files of the same model seen from further away: `NAME_1`, `NAME_2` and so on.
    fn add_far_surfaces(&mut self, surfaces: &mut Vec<Surface>) -> Result<(), ModelError> {
        let ending = extension(self.name);
        let Some(base) = self.name.strip_suffix(ending) else {
            return Ok(());
        };
        let Some(base) = base.strip_suffix('.') else {
            return Ok(());
        };
        let mut near = 0;
        let mut distance: u8 = 1;
        while let Some(file) = self.file(&format!("{base}_{distance}.{ending}")) {
            let header = Header::read(&file)?;
            let further = self.md3_surfaces(&file, &header)?;
            if further.is_empty() {
                break;
            }
            for surface in surfaces.iter_mut().skip(near) {
                let [_, end] = &mut surface.distances;
                *end = f32::from(distance);
            }
            near = surfaces.len();
            surfaces.extend(further.into_iter().map(|surface| Surface {
                distances: [f32::from(distance), 0.0],
                ..surface
            }));
            let Some(next) = distance.checked_add(1) else {
                break;
            };
            distance = next;
        }
        Ok(())
    }

    fn md3_surfaces(&mut self, bytes: &[u8], header: &Header) -> Result<Vec<Surface>, ModelError> {
        let mut surfaces = Vec::new();
        let mut at = header.surfaces_at;
        for index in 0..header.surfaces {
            let (surface, size) = self.md3_surface(bytes.get(at..).unwrap_or_default(), index)?;
            surfaces.push(surface);
            at = at.saturating_add(size);
        }
        Ok(surfaces)
    }

    /// A surface, and how many bytes it is long.
    fn md3_surface(&mut self, bytes: &[u8], index: usize) -> Result<(Surface, usize), ModelError> {
        let mut file = bytes_at(bytes, 0);
        if file.take(IDENT.len())? != IDENT {
            self.warn("Warning: md3 sub-surface doesn't match ident");
        }
        let mut surface = Surface::new(&file.name(NAME)?, index);
        let (_flags, frames, shaders) = (file.int()?, file.size()?, file.size()?);
        let (vertices, triangles) = (file.size()?, file.size()?);
        let (triangles_at, shaders_at, texture_at) = (file.size()?, file.size()?, file.size()?);
        let (vertices_at, size) = (file.size()?, file.size()?);
        if frames > bytes.len() {
            return Err(ModelError::Truncated);
        }

        for n in 0..vertices {
            let mut file = bytes_at(bytes, record(texture_at, n, TEXTURE_PLACE));
            surface.texture_places.push([file.float()?, file.float()?]);
        }
        for n in 0..triangles {
            let mut file = bytes_at(bytes, record(triangles_at, n, TRIANGLE));
            let corners = [file.int()?, file.int()?, file.int()?]
                .map(|corner| usize::try_from(corner).unwrap_or(usize::MAX));
            surface.triangles.push(corners);
        }
        for triangle in &mut surface.triangles {
            if triangle.iter().any(|corner| *corner >= vertices) {
                *triangle = [0; CORNERS];
                let name = surface.name.clone();
                self.warn_about("Warning: surface {?} has invalid vertex indexes", name);
            }
        }
        let mut poses = Vec::new();
        for frame in 0..frames {
            let first = frame.saturating_mul(vertices);
            let pose = (0..vertices)
                .map(|n| read_vertex(bytes, record(vertices_at, first.saturating_add(n), VERTEX)));
            poses.push(pose.collect::<Result<Vec<_>, _>>()?);
        }
        surface.vertices = Vertices::Posed(poses);
        for n in 0..shaders {
            let name = bytes_at(bytes, record(shaders_at, n, SHADER)).name(NAME)?;
            surface.skins.push(Skin {
                name: super::shortened(&name),
                ..Skin::of_shader(&name, 0.0)
            });
        }
        // Quake III's tools give a surface seen from further away another name, such as `head_1`.
        if let [name @ .., b'_', _] = surface.name.as_slice()
            && !name.is_empty()
        {
            surface.name = name.to_vec();
        }
        Ok((surface, size))
    }
}

/// `md3XyzNormal_t`: a place in sixty-fourths, and a direction in two angles.
fn read_vertex(bytes: &[u8], at: usize) -> Result<Vertex, ModelError> {
    let mut file = bytes_at(bytes, at);
    let place = [file.ushort()?, file.ushort()?, file.ushort()?];
    let place = place.map(|part| f32::from(part.cast_signed()) / PLACE_PARTS);
    let [latitude, longitude] = file
        .ushort()?
        .to_le_bytes()
        .map(|angle| f64::from(single(f64::from(angle) * (2.0 * PI) * (1.0 / TURN_PARTS))));
    Ok(Vertex {
        place: Vec3::from(place),
        normal: Vec3::new(
            single(longitude.cos() * latitude.sin()),
            single(longitude.sin() * latitude.sin()),
            single(latitude.cos()),
        ),
    })
}
