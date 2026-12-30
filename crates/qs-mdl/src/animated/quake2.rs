// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/com_mesh.c, Mod_LoadQ2Model, Q2MD2_LoadSkins
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, COM_CleanUpPath

//! Quake II's models (FTEMDL-7).

use std::collections::HashMap;

use qs_units::{Bounds, Vec3};

use super::messages::ModelError;
use super::quake::packed_vertex;
use super::reading::{Loader, bytes_at, record};
use super::{
    AliasModel, Animation, CORNERS, Skin, SkinFrame, Surface, Vertex, Vertices, shortened,
};
use crate::mdl::make::single;

/// `MD2ALIAS_VERSION`.
const VERSION: i32 = 8;
/// Where `version` is in the header.
const VERSION_AT: usize = 4;
/// `MD2MAX_SKINNAME`.
const SKIN_NAME: usize = 64;
/// `char name[16]` of a frame.
pub(super) const FRAME_NAME: usize = 16;
/// The fewest vertices and places on the picture.
const FEWEST: i32 = 3;
/// The largest byte.
const LARGEST_BYTE: f32 = 255.0;
/// The middle of a dot of the picture.
const HALF: f64 = 0.5;
/// The size of a `dmd2stvert_t`.
const SKIN_PLACE: usize = 4;

/// `md2_t` after its version.
struct Header {
    width: i32,
    height: i32,
    frame_size: usize,
    skins: usize,
    triangles: usize,
    frames: usize,
    skins_at: usize,
    places_at: usize,
    triangles_at: usize,
    frames_at: usize,
}

impl Header {
    fn read(bytes: &[u8]) -> Result<Self, ModelError> {
        let mut file = bytes_at(bytes, VERSION_AT);
        let version = file.int()?;
        if version != VERSION {
            return Err(ModelError::error_about(
                "{} has wrong version number ({?} should be 8)",
                version.to_string(),
            ));
        }
        let (width, height, frame_size) = (file.int()?, file.int()?, file.int()?);
        let (skins, vertices, places) = (file.int()?, file.int()?, file.int()?);
        let (triangles, _commands, frames) = (file.int()?, file.int()?, file.int()?);
        if frames < 1
            || skins < 0
            || triangles < 1
            || vertices < FEWEST
            || places < FEWEST
            || frame_size < 1
            || height < 1
            || width < 1
        {
            return Err(ModelError::error("Model {} has an invalid quantity"));
        }
        let size = |number: i32| usize::try_from(number).map_err(|_| ModelError::Truncated);
        Ok(Self {
            width,
            height,
            frame_size: size(frame_size)?,
            skins: size(skins)?,
            triangles: size(triangles)?,
            frames: size(frames)?,
            skins_at: file.size()?,
            places_at: file.size()?,
            triangles_at: file.size()?,
            frames_at: file.size()?,
        })
    }
}

impl Loader<'_> {
    pub(super) fn read_quake2(&mut self, bytes: &[u8]) -> Result<AliasModel, ModelError> {
        let header = Header::read(bytes)?;
        let mut surface = Surface::new(self.name.as_bytes(), 0);
        surface.skins = named_skins(bytes, header.skins_at, header.skins)?;

        // Each vertex of the surface is a pair of a vertex and a place on the picture.
        let mut pairs = Vec::new();
        let mut known = HashMap::new();
        let mut file = bytes_at(bytes, header.triangles_at);
        for _ in 0..header.triangles {
            let vertices = [file.ushort()?, file.ushort()?, file.ushort()?].map(usize::from);
            let places = [file.ushort()?, file.ushort()?, file.ushort()?].map(usize::from);
            let mut triangle = [0; CORNERS];
            for ((corner, vertex), place) in triangle.iter_mut().zip(vertices).zip(places) {
                *corner = *known.entry((vertex, place)).or_insert_with(|| {
                    pairs.push((vertex, place));
                    pairs.len().saturating_sub(1)
                });
            }
            surface.triangles.push(triangle);
        }
        for (_, place) in &pairs {
            let mut file = bytes_at(bytes, record(header.places_at, *place, SKIN_PLACE));
            let (s, t) = (file.ushort()?.cast_signed(), file.ushort()?.cast_signed());
            let part = |at: i16, size: i32| single((f64::from(at) + HALF) / f64::from(size));
            surface
                .texture_places
                .push([part(s, header.width), part(t, header.height)]);
        }

        let corners: Vec<usize> = pairs.iter().map(|(vertex, _)| *vertex).collect();
        let mut poses = Vec::new();
        let mut animations = Vec::new();
        let mut around: Option<Bounds> = None;
        for n in 0..header.frames {
            let at = record(header.frames_at, n, header.frame_size);
            let frame = ScaledFrame::read(bytes, at, &corners)?;
            around = Some(around.map_or(frame.bounds, |all| all.joined(frame.bounds)));
            animations.push(Animation {
                name: frame.name,
                poses: vec![n],
                action: 0,
                ..Animation::default()
            });
            poses.push(frame.vertices);
        }
        surface.vertices = Vertices::Posed(poses);
        let mut model = AliasModel {
            surfaces: vec![surface],
            animations,
            bounds: around.unwrap_or_default(),
            ..AliasModel::default()
        };
        self.regroup(&mut model);
        self.read_events(&mut model);
        Ok(model)
    }
}

/// `dmd2aliasframe_t`: a frame whose vertices are bytes that the frame scales.
pub(super) struct ScaledFrame {
    pub(super) name: Vec<u8>,
    pub(super) vertices: Vec<Vertex>,
    /// The box that the bytes can reach.
    pub(super) bounds: Bounds,
}

impl ScaledFrame {
    /// The frame at `at`, with those of its vertices that `corners` names.
    pub(super) fn read(bytes: &[u8], at: usize, corners: &[usize]) -> Result<Self, ModelError> {
        let mut file = bytes_at(bytes, at);
        let (scale, origin) = (file.vector()?, file.vector()?);
        let name = file.name(FRAME_NAME)?;
        let packed = bytes.get(file.pos()..).ok_or(ModelError::Truncated)?;
        let vertices = corners.iter().map(|corner| {
            let vertex = packed_vertex(packed, *corner)?;
            Ok(Vertex {
                place: origin + scale.mul_each(Vec3::from(vertex.place)),
                normal: vertex.normal,
            })
        });
        let furthest = origin.scaled_add(LARGEST_BYTE, scale);
        Ok(Self {
            name,
            vertices: vertices.collect::<Result<_, _>>()?,
            bounds: Bounds::between(origin, furthest),
        })
    }
}

/// `Q2MD2_LoadSkins`: skins that are the names of pictures.
pub(super) fn named_skins(bytes: &[u8], at: usize, count: usize) -> Result<Vec<Skin>, ModelError> {
    let mut file = bytes_at(bytes, at);
    let mut skins = Vec::new();
    for _ in 0..count {
        let name = file.name(SKIN_NAME)?;
        skins.push(Skin {
            frames: vec![SkinFrame {
                shader: shortened(&cleaned_path(&name)),
                ..SkinFrame::default()
            }],
            ..Skin::default()
        });
    }
    Ok(skins)
}

/// `COM_CleanUpPath`: a path with `/` for each `\`, without `..` and the folder before it, and
/// without a `/` in front.
fn cleaned_path(path: &[u8]) -> Vec<u8> {
    const UP: &[u8] = b"..";
    let mut path: Vec<u8> = path
        .iter()
        .map(|byte| if *byte == b'\\' { b'/' } else { *byte })
        .collect();
    while let Some(up) = path.windows(UP.len()).position(|part| part == UP) {
        let before = path.get(..up).unwrap_or_default();
        let folder = before.iter().rposition(|byte| *byte == b'/').unwrap_or(up);
        path.drain(folder..up.saturating_add(UP.len()));
    }
    let start = path.iter().position(|byte| *byte != b'/');
    path.split_off(start.unwrap_or(path.len()))
}
