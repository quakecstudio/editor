// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2001 James 'Ender' Brown [ender@quakesrc.org]
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_hlmdl.c, HLMDL_PrepareVerticies, HLMDL_DeDupe, Mod_LoadHLModel

//! What a Half-Life model looks like: its triangles, textures and skins (FTEMDL-14).

use std::collections::HashMap;

use qs_units::Vec3;

use super::{LONG_NAME, List};
use crate::animated::reading::{bytes_at, record};
use crate::animated::{CORNERS, ModelError, Vertex};

/// The sizes of the file's records.
const PART: usize = 76;
const CHOICE: usize = 112;
const MESH: usize = 20;
const TEXTURE: usize = 80;
const PLACE: usize = 12;
const SHORT: usize = 2;
/// The bytes of a palette.
const PALETTE: usize = 768;
/// The bit of a run of corners that makes it a fan.
const FAN: u16 = 0x8000;

/// What `HLMDLFL_` flags a texture has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextureFlags(i32);

impl TextureFlags {
    /// `HLMDLFL_CHROME`: the picture is a reflection.
    pub const CHROME: Self = Self(0x0002);
    /// `HLMDLFL_FULLBRIGHT`.
    pub const FULLBRIGHT: Self = Self(0x0004);
    /// `HLMDLFL_MASKED`: the last colour is not drawn.
    pub const MASKED: Self = Self(0x0040);
    /// `HLMDLFL_ALPHASOLID`.
    pub const ALPHA_SOLID: Self = Self(0x0800);

    /// Whether the texture has no flags.
    #[must_use]
    pub const fn are_none(self) -> bool {
        self.0 == 0
    }

    /// Whether `flag` is among them.
    #[must_use]
    pub const fn has(self, flag: Self) -> bool {
        self.0 & flag.0 != 0
    }
}

/// `hlmdl_tex_t`: a picture of a byte for each dot, and its palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HalfLifeTexture {
    pub name: Vec<u8>,
    pub flags: TextureFlags,
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
    pub palette: Vec<u8>,
}

/// Triangles with one texture. A model shows one of the choices of each of its parts.
#[derive(Clone, Debug, PartialEq)]
pub struct HalfLifeMesh {
    pub part: usize,
    pub choice: usize,
    /// Its place in a skin, which says what texture it has.
    pub skin_place: usize,
    pub triangles: Vec<[usize; CORNERS]>,
    /// The vertices as the bone that carries each sees it, and that bone.
    pub vertices: Vec<(Vertex, usize)>,
    /// In dots of the texture.
    pub texture_places: Vec<[u16; 2]>,
}

/// A corner of a triangle: a vertex, a normal, and a place on the texture.
type Corner = [u16; 4];

pub(super) fn read_textures(bytes: &[u8], list: List) -> Result<Vec<HalfLifeTexture>, ModelError> {
    list.each(bytes, TEXTURE, |file| {
        let name = file.name(LONG_NAME)?;
        let flags = TextureFlags(file.int()?);
        let (width, height, at) = (file.size()?, file.size()?, file.size()?);
        let size = width.checked_mul(height).ok_or(ModelError::Truncated)?;
        let mut file = bytes_at(bytes, at);
        Ok(HalfLifeTexture {
            name,
            flags,
            width,
            height,
            pixels: file.take(size)?.to_vec(),
            palette: file.take(PALETTE)?.to_vec(),
        })
    })
}

pub(super) fn read_skins(
    bytes: &[u8],
    size: usize,
    skins: List,
) -> Result<Vec<Vec<usize>>, ModelError> {
    skins.each(bytes, size.saturating_mul(SHORT), |file| {
        (0..size).map(|_| file.ushort().map(usize::from)).collect()
    })
}

pub(super) fn read_meshes(
    bytes: &[u8],
    parts: List,
    bones: usize,
) -> Result<Vec<HalfLifeMesh>, ModelError> {
    let parts = parts.each(bytes, PART, |file| {
        let _name = file.name(LONG_NAME)?;
        let (count, _base) = (file.size()?, file.int()?);
        Ok(List {
            count,
            at: file.size()?,
        })
    })?;
    let mut meshes = Vec::new();
    for (part, choices) in parts.into_iter().enumerate() {
        for choice in 0..choices.count {
            let mut file = bytes_at(bytes, record(choices.at, choice, CHOICE));
            let _name = file.name(LONG_NAME)?;
            let (_unknown, _radius) = (file.int()?, file.float()?);
            let own = List::read(&mut file)?;
            let _vertices = file.int()?;
            let (bones_at, vertices_at) = (file.size()?, file.size()?);
            let _unknown = (file.int()?, file.int()?);
            let normals_at = file.size()?;
            for n in 0..own.count {
                let mut file = bytes_at(bytes, record(own.at, n, MESH));
                let (_triangles, corners_at) = (file.int()?, file.size()?);
                let skin_place = file.size()?;
                let (triangles, corners) = read_triangles(bytes, corners_at)?;
                let mut mesh = HalfLifeMesh {
                    part,
                    choice,
                    skin_place,
                    triangles,
                    vertices: Vec::new(),
                    texture_places: Vec::new(),
                };
                for [vertex, normal, s, t] in corners {
                    let (vertex, normal) = (usize::from(vertex), usize::from(normal));
                    let vector = |at: usize, n: usize| -> Result<Vec3, ModelError> {
                        bytes_at(bytes, record(at, n, PLACE)).vector()
                    };
                    let shown = Vertex {
                        place: vector(vertices_at, vertex)?,
                        normal: vector(normals_at, normal)?,
                    };
                    let bone = bytes.get(bones_at.saturating_add(vertex));
                    let bone = bone.copied().map(usize::from);
                    let bone = bone.filter(|bone| *bone < bones);
                    mesh.vertices
                        .push((shown, bone.ok_or(ModelError::Truncated)?));
                    mesh.texture_places.push([s, t]);
                }
                meshes.push(mesh);
            }
        }
    }
    Ok(meshes)
}

/// The triangles of a mesh and its corners. The file has them as fans and strips: a count, under 0
/// for a fan, then the corners. A count of 0 ends them.
fn read_triangles(
    bytes: &[u8],
    at: usize,
) -> Result<(Vec<[usize; CORNERS]>, Vec<Corner>), ModelError> {
    let mut file = bytes_at(bytes, at);
    let mut known: HashMap<Corner, usize> = HashMap::new();
    let mut corners: Vec<Corner> = Vec::new();
    let mut triangles = Vec::new();
    loop {
        let count = file.ushort()?;
        if count == 0 {
            return Ok((triangles, corners));
        }
        let is_fan = count & FAN != 0;
        let count = if is_fan { count.wrapping_neg() } else { count };
        let mut run = Vec::new();
        for _ in 0..count {
            let corner = [
                file.ushort()?,
                file.ushort()?,
                file.ushort()?,
                file.ushort()?,
            ];
            run.push(*known.entry(corner).or_insert_with(|| {
                corners.push(corner);
                corners.len().saturating_sub(1)
            }));
        }
        if is_fan {
            if let [first, rest @ ..] = run.as_slice() {
                for pair in rest.windows(2) {
                    if let [second, third] = pair {
                        triangles.push([*first, *second, *third]);
                    }
                }
            }
        } else {
            // Every other triangle of a strip is turned round.
            for (n, corners) in run.windows(CORNERS).enumerate() {
                if let [a, b, c] = corners {
                    triangles.push(if n % 2 == 0 {
                        [*a, *b, *c]
                    } else {
                        [*b, *a, *c]
                    });
                }
            }
        }
    }
}
