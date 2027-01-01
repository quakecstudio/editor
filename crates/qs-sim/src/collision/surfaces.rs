// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, getsurface_clippointpoly, getsurface_clippointtri, Mod_GetSurfaceNearPoint
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_model.c, Mod_LoadTextures, Mod_LoadTexinfo, ModQ1_Batches_BuildQ1Q2Poly

//! The faces of the brush models, which a program of FTEQW's can look at (FTEBI-20).

use std::sync::Arc;

use qc_vm::convert::int_to_float;
use qs_bsp::{BSP_TEX_SPECIAL, Bsp, BspVersion, Model, SURF_PLANEBACK, Texinfo, Texture};
use qs_units::Vec3;

/// The corners of a triangle.
const TRIANGLE: usize = 3;
/// The width and height of the picture that the server gives every lightmap.
const LIGHTMAP_SIZE: f32 = 128.0;
/// The width and height of the picture that a missing texture has.
const MISSING_SIZE: f32 = 16.0;
/// The units of the map to a sample of light.
const LUXEL: f32 = 16.0;
/// The middle of a sample.
const HALF_LUXEL: f32 = 8.0;

/// What a program can ask of a corner of a face, by FTE's numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Attribute {
    /// Where it is.
    Position,
    /// The way that the texture's width goes.
    Across,
    /// The way that the texture's height goes, upwards.
    Up,
    /// The way that the face looks.
    Normal,
    /// The place in the texture, 1 for its whole size.
    Texture,
    /// The place in the lightmap, 1 for its whole size.
    Light,
    /// The colour.
    Colour,
}

impl Attribute {
    /// The attributes in the order of FTE's numbers.
    pub(crate) const ALL: [Self; 7] = [
        Self::Position,
        Self::Across,
        Self::Up,
        Self::Normal,
        Self::Texture,
        Self::Light,
        Self::Colour,
    ];
}

/// A face as FTE builds it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Surface {
    /// Its corners, in their order.
    corners: Vec<Vec3>,
    normal: Vec3,
    dist: f32,
    /// Whether it looks away from its plane's normal.
    back: bool,
    axes: [Vec3; 2],
    offsets: [f32; 2],
    texture: Option<usize>,
    mins: [f32; 2],
}

/// The name and size of a texture.
#[derive(Clone, Debug, PartialEq)]
struct Picture {
    name: Vec<u8>,
    size: [f32; 2],
}

impl Picture {
    /// The texture of number `number`, for a place where the file has none.
    fn missing(number: usize) -> Self {
        Self {
            name: format!("unnamed{number}").into_bytes(),
            size: [MISSING_SIZE; 2],
        }
    }

    /// `Mod_LoadTextures`: every texture of `bsp`. A file with none is as one with a texture that is
    /// missing.
    fn all(bsp: &Bsp<'_>) -> Vec<Self> {
        if bsp.textures.is_empty() {
            return vec![Self::missing(0)];
        }
        (bsp.textures.iter().enumerate())
            .map(|(number, texture)| match texture {
                Some(texture) => Self::new(number, texture),
                None => Self::missing(number),
            })
            .collect()
    }

    fn new(number: usize, texture: &Texture<'_>) -> Self {
        let size = [texture.width, texture.height].map(|size| {
            let size = i32::try_from(size.wrapping_shl(texture.shift)).unwrap_or(i32::MAX);
            // One with no size is not divided by.
            int_to_float(size.max(1))
        });
        let name = match texture.name.as_slice() {
            [] => Self::missing(number).name,
            name => name.to_vec(),
        };
        Self { name, size }
    }

    /// `Mod_LoadTexinfo`: a liquid whose faces have light says so in its name.
    fn lit(&mut self, version: BspVersion) {
        let liquid = match self.name.first() {
            Some(b'*') => true,
            Some(b'!') => version == BspVersion::Valve,
            _ => false,
        };
        if liquid && !self.name.contains(&b'#') {
            self.name.extend_from_slice(b"#LIT");
        }
    }
}

/// The faces and textures of one file.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shape {
    surfaces: Vec<Surface>,
    pictures: Vec<Picture>,
    clip: Clip,
}

/// How a point is brought onto a face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Clip {
    /// Onto the whole face, as for a map of Quake's.
    Polygon,
    /// Onto each of its triangles, as for a map of Half-Life's.
    Triangles,
}

/// The faces of one brush model.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Surfaces {
    shape: Arc<Shape>,
    first: usize,
    count: usize,
}

/// The nearest place to a point that has been found, and the square of how far it is.
#[derive(Clone, Copy)]
struct Nearest {
    place: Vec3,
    square: f32,
}

impl Nearest {
    /// Takes `place` when it is nearer to `point`.
    fn offer(&mut self, point: Vec3, place: Vec3) {
        let away = place - point;
        let square = away.dot(away);
        if square < self.square {
            *self = Self { place, square };
        }
    }
}

impl Surfaces {
    /// The faces of `model`, one of the file whose shape is `shape`.
    pub(super) fn new(shape: &Arc<Shape>, model: &Model) -> Self {
        Self {
            shape: Arc::clone(shape),
            first: model.firstface,
            count: model.numfaces,
        }
    }

    /// Face `number` of the model, from 0.
    pub(crate) fn surface(&self, number: usize) -> Option<&Surface> {
        if number >= self.count {
            return None;
        }
        self.shape.surfaces.get(self.first.checked_add(number)?)
    }

    /// The name of texture `number` of the file, when it has one of that number.
    pub(crate) fn texture(&self, number: usize) -> Option<&[u8]> {
        Some(&self.shape.pictures.get(number)?.name)
    }

    /// The name of the texture that `surface` has.
    pub(crate) fn texture_of(&self, surface: &Surface) -> Option<&[u8]> {
        self.texture(surface.texture?)
    }

    /// `Mod_GetSurfaceNearPoint`: the number of the face that is nearest to `point`.
    pub(crate) fn nearest(&self, point: Vec3) -> Option<usize> {
        let mut nearest = Nearest {
            place: Vec3::ZERO,
            square: f32::MAX,
        };
        let mut found = None;
        for number in 0..self.count {
            let before = nearest.square;
            if let Some(surface) = self.surface(number) {
                surface.clip(self.shape.clip, point, &mut nearest);
            }
            if nearest.square < before {
                found = Some(number);
            }
        }
        found
    }

    /// The place on `surface` that is nearest to `point`.
    pub(crate) fn onto(&self, surface: &Surface, point: Vec3) -> Vec3 {
        let mut nearest = Nearest {
            place: point,
            square: f32::MAX,
        };
        surface.clip(self.shape.clip, point, &mut nearest);
        nearest.place
    }

    /// Attribute `attribute` of corner `corner` of `surface`.
    pub(crate) fn attribute(
        &self,
        surface: &Surface,
        corner: usize,
        attribute: Attribute,
    ) -> Option<Vec3> {
        let place = *surface.corners.get(corner)?;
        let [across, down] = surface.axes;
        Some(match attribute {
            Attribute::Position => place,
            Attribute::Across => surface.along(across),
            Attribute::Up => surface.along(-down),
            Attribute::Normal => surface.normal(),
            Attribute::Texture => {
                let picture = surface.texture.and_then(|n| self.shape.pictures.get(n));
                let [wide, high] = picture.map_or([1.0; 2], |picture| picture.size);
                let [s, t] = surface.texel(place);
                Vec3::new(s / wide, t / high, 0.0)
            }
            Attribute::Light => {
                let [s, t] = surface.texel(place);
                let [first_s, first_t] = surface.mins;
                let sample =
                    |at: f32, first: f32| (at - first + HALF_LUXEL) / (LIGHTMAP_SIZE * LUXEL);
                Vec3::new(sample(s, first_s), sample(t, first_t), 0.0)
            }
            Attribute::Colour => Vec3::new(1.0, 1.0, 1.0),
        })
    }
}

impl Surface {
    fn new(bsp: &Bsp<'_>, face: &qs_bsp::Face, pictures: usize) -> Self {
        let edges = face.firstedge..face.firstedge.saturating_add(face.numedges);
        let corners = edges
            .map(|n| {
                let edge = bsp.surfedges.get(n).copied().unwrap_or(0);
                let end = usize::from(edge <= 0);
                let vertex = usize::try_from(edge.unsigned_abs())
                    .ok()
                    .and_then(|edge| bsp.edges.get(edge)?.get(end).copied())
                    .and_then(|vertex| usize::try_from(vertex).ok())
                    .unwrap_or(0);
                bsp.vertexes
                    .get(vertex)
                    .copied()
                    .map_or(Vec3::ZERO, Vec3::from)
            })
            .collect();
        let plane = bsp.planes.get(face.planenum);
        let texinfo = bsp.texinfo.get(face.texinfo);
        let [[a, b, c, s], [d, e, f, t]] = texinfo.map_or_default(|texinfo| texinfo.vecs);
        Self {
            corners,
            normal: plane.map_or(Vec3::ZERO, |plane| Vec3::from(plane.normal)),
            dist: plane.map_or(0.0, |plane| plane.dist),
            back: face.flags & SURF_PLANEBACK != 0,
            axes: [Vec3::new(a, b, c), Vec3::new(d, e, f)],
            offsets: [s, t],
            texture: texinfo.and_then(|texinfo| picture_of(texinfo, pictures)),
            mins: face.texturemins.map(|min| int_to_float(i32::from(min))),
        }
    }

    /// The way that the face looks.
    pub(crate) fn normal(&self) -> Vec3 {
        if self.back { -self.normal } else { self.normal }
    }

    /// The corners of each triangle of the face: a fan from its first corner.
    pub(crate) fn triangle(&self, number: usize) -> Option<[usize; TRIANGLE]> {
        (number < self.triangles()).then(|| [0, number.saturating_add(1), number.saturating_add(2)])
    }

    /// How many corners the face has.
    pub(crate) fn corner_count(&self) -> usize {
        self.corners.len()
    }

    /// How many triangles the face has.
    pub(crate) fn triangles(&self) -> usize {
        self.corners.len().saturating_sub(2)
    }

    /// The place of `at` in the texture, in its pixels.
    fn texel(&self, at: Vec3) -> [f32; 2] {
        let [across, down] = self.axes;
        let [s, t] = self.offsets;
        [at.dot(across) + s, at.dot(down) + t]
    }

    /// `axis` along the face, 1 long.
    fn along(&self, axis: Vec3) -> Vec3 {
        let normal = self.normal();
        axis.scaled_add(-normal.dot(axis), normal).normalize().0
    }

    fn clip(&self, how: Clip, point: Vec3, nearest: &mut Nearest) {
        match how {
            Clip::Polygon => self.clip_polygon(point, nearest),
            Clip::Triangles => self.clip_triangles(point, nearest),
        }
    }

    /// `getsurface_clippointpoly`, which moves a point away from the plane by its distance, and not to
    /// the plane (FTEBI-20.4).
    fn clip_polygon(&self, point: Vec3, nearest: &mut Nearest) {
        let dist = point.dot(self.normal) - self.dist;
        if dist * dist >= nearest.square {
            return;
        }
        let mut place = point.scaled_add(dist, self.normal);
        let next = self.corners.iter().cycle().skip(1);
        let edges: Vec<(Vec3, Vec3)> = self.corners.iter().copied().zip(next.copied()).collect();
        for &(from, to) in edges.iter().rev() {
            let across = (to - from).cross(self.normal);
            let across = if self.back { across } else { -across };
            let (across, _) = across.normalize();
            let dist = to.dot(across) - place.dot(across);
            if dist < 0.0 {
                place = place.scaled_add(dist, across);
            }
        }
        nearest.offer(point, place);
    }

    /// `getsurface_clippointtri`.
    fn clip_triangles(&self, point: Vec3, nearest: &mut Nearest) {
        for number in 0..self.triangles() {
            let Some(corners) = self.triangle(number) else {
                continue;
            };
            let [a, b, c] = corners.map(|n| self.corners.get(n).copied().unwrap_or_default());
            let normal = (c - b).cross(a - b);
            if normal.is_zero() {
                continue;
            }
            let (normal, _) = normal.normalize();
            let dist = point.dot(normal) - a.dot(normal);
            if dist * dist >= nearest.square {
                continue;
            }
            let mut place = point.scaled_add(-dist, normal);
            for (from, to) in [(a, b), (b, c), (c, a)] {
                let (across, _) = (from - to).cross(normal).normalize();
                let dist = place.dot(across) - from.dot(across);
                if dist < 0.0 {
                    place = place.scaled_add(-dist, across);
                }
            }
            nearest.offer(point, place);
        }
    }
}

impl Shape {
    pub(super) fn new(bsp: &Bsp<'_>) -> Self {
        let mut pictures = Picture::all(bsp);
        for texinfo in &bsp.texinfo {
            if texinfo.flags & BSP_TEX_SPECIAL == 0
                && let Some(picture) = picture_of(texinfo, pictures.len())
                && let Some(picture) = pictures.get_mut(picture)
            {
                picture.lit(bsp.version);
            }
        }
        Self {
            surfaces: (bsp.faces.iter())
                .map(|face| Surface::new(bsp, face, pictures.len()))
                .collect(),
            pictures,
            clip: match bsp.version {
                BspVersion::Valve => Clip::Triangles,
                BspVersion::Bsp29
                | BspVersion::Bsp2Psb
                | BspVersion::Bsp2
                | BspVersion::Quake64 => Clip::Polygon,
            },
        }
    }
}

/// `textures[miptex % numtextures]`: which of `count` textures a texinfo names.
fn picture_of(texinfo: &Texinfo, count: usize) -> Option<usize> {
    let miptex = usize::try_from(texinfo.miptex).ok()?;
    miptex.checked_rem(count)
}

#[cfg(test)]
pub(crate) mod tests;
