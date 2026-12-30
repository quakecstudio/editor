// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_backend.c, tcgen, tcgen_environment, tcmod, colourgen, alphagen, deformgen
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/mathlib.c, VVPerpendicularVector, VectorVectors

//! What a pass of a material does to the corners of what it is drawn on (FTEMAT-9).

use core::f32::consts::TAU;

use qc_vm::convert::{float_to_int, int_to_float};
use qs_sim::client_program::Shape;
use qs_units::Vec3;

use super::waves::{Noise, sine};
use crate::material::{AlphaFrom, ColorFrom, Deform, Moved, Pass, PlaceFrom};
use crate::{RGB, RGBA_BYTES};

const QUARTER: f32 = 0.25;
const HALF: f32 = 0.5;
/// The corners of a sprite, and the indices of its two triangles.
const CORNERS: usize = 4;
const SPRITE_INDICES: usize = 6;

/// What is drawn with a material: its corners in the space of the entity, and what they are joined
/// to.
#[derive(Clone, Debug, Default)]
pub(super) struct Surface {
    pub(super) places: Vec<Vec3>,
    pub(super) textures: Vec<[f32; 2]>,
    /// None for corners that are white.
    pub(super) colors: Vec<[f32; RGBA_BYTES]>,
    /// None for what has no normals.
    pub(super) normals: Vec<Vec3>,
    pub(super) indices: Vec<u32>,
    pub(super) shape: Shape,
}

/// The entity that a surface is of, as its material sees it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Wearer {
    /// `shaderRGBAf`.
    pub(super) color: [f32; RGBA_BYTES],
    pub(super) shirt: [f32; RGB],
    pub(super) trousers: [f32; RGB],
}

impl Default for Wearer {
    fn default() -> Self {
        Self {
            color: [1.0; RGBA_BYTES],
            shirt: [1.0; RGB],
            trousers: [1.0; RGB],
        }
    }
}

/// From where and when a surface is seen, in the space of the entity.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sight<'a> {
    pub(super) eye: Vec3,
    pub(super) right: Vec3,
    pub(super) up: Vec3,
    pub(super) time: f32,
    pub(super) noise: &'a Noise,
}

impl Sight<'_> {
    /// The way to the eye from `place`.
    fn way_to_eye(&self, place: Vec3) -> Vec3 {
        (self.eye - place).normalize().0
    }
}

impl Surface {
    /// `tcgen`, `tcmod`: where on its image `pass` draws each corner.
    pub(super) fn textures_of(&self, pass: &Pass, sight: &Sight<'_>) -> Vec<[f32; 2]> {
        let of_places = |on: &dyn Fn(Vec3) -> [f32; 2]| {
            self.places.iter().map(|at| on(*at)).collect::<Vec<_>>()
        };
        let of_normals = |on: &dyn Fn(Vec3, Vec3) -> [f32; 2]| {
            let corners = self.places.iter().zip(&self.normals);
            corners.map(|(at, normal)| on(*at, *normal)).collect()
        };
        let mut textures: Vec<_> = match pass.place {
            PlaceFrom::Environment if !self.normals.is_empty() => of_normals(&|at, normal| {
                let viewer = sight.way_to_eye(at);
                let mirrored = normal * (2.0 * normal.dot(viewer)) - viewer;
                [HALF + HALF * mirrored.y(), HALF - HALF * mirrored.z()]
            }),
            PlaceFrom::Normal if !self.normals.is_empty() => {
                of_normals(&|_, normal| [normal.x(), normal.y()])
            }
            PlaceFrom::Vectors([across, down]) => of_places(&|at| [across.dot(at), down.dot(at)]),
            PlaceFrom::View => of_places(&|at| {
                let way = at - sight.eye;
                [way.x(), way.y()]
            }),
            PlaceFrom::Texture
            | PlaceFrom::Lightmap
            | PlaceFrom::Environment
            | PlaceFrom::Normal => self.textures.clone(),
        };
        for moved in &pass.moves {
            moved.apply(&mut textures, sight);
        }
        textures
    }

    /// `colourgen` and `alphagen`: the colour of each corner in `pass`, whose alpha is `opaque`
    /// when the pass does not say.
    pub(super) fn colors_of(
        &self,
        pass: &Pass,
        opaque: f32,
        (wearer, sight): (&Wearer, &Sight<'_>),
        (portal_distance, light): (f32, &[[f32; RGB]]),
    ) -> Vec<[f32; RGBA_BYTES]> {
        let own = |n: usize| self.colors.get(n).copied().unwrap_or([1.0; RGBA_BYTES]);
        let [red, green, blue, alpha] = wearer.color;
        let entity = [red, green, blue];
        let inverted = |color: [f32; RGB]| color.map(|channel| 1.0 - channel);
        let wave = match pass.color {
            ColorFrom::Wave(wave) => wave.value(sight.time, 0.0, sight.noise).clamp(0.0, 1.0),
            _ => 1.0,
        };
        let steady = match pass.alpha {
            AlphaFrom::Opaque => opaque,
            AlphaFrom::Constant(alpha) => alpha,
            AlphaFrom::Wave(wave) => wave.value(sight.time, 0.0, sight.noise).clamp(0.0, 1.0),
            AlphaFrom::Portal => self.places.first().map_or(1.0, |first| {
                ((sight.eye - *first).length() / portal_distance).clamp(0.0, 1.0)
            }),
            AlphaFrom::Entity => alpha.clamp(0.0, 1.0),
            AlphaFrom::Vertex | AlphaFrom::Specular => 1.0,
        };
        let color = |(n, place): (usize, &Vec3)| {
            let [r, g, b, a] = own(n);
            let [r, g, b] = match pass.color {
                ColorFrom::Unsaid | ColorFrom::White => [1.0; RGB],
                ColorFrom::Wave(_) => [wave; RGB],
                ColorFrom::Entity => entity,
                ColorFrom::EntityInverted => inverted(entity),
                ColorFrom::Vertex => [r, g, b],
                ColorFrom::VertexMultiplied => [r * a, g * a, b * a],
                ColorFrom::VertexInverted => inverted([r, g, b]),
                ColorFrom::Lighting => light.get(n).copied().unwrap_or([1.0; RGB]),
                ColorFrom::EntityLighting => {
                    let [r, g, b] = light.get(n).copied().unwrap_or([1.0; RGB]);
                    [r * red, g * green, b * blue]
                }
                ColorFrom::Constant(color) => color,
                ColorFrom::Shirt => wearer.shirt,
                ColorFrom::Trousers => wearer.trousers,
            };
            let a = match pass.alpha {
                AlphaFrom::Vertex => a,
                AlphaFrom::Specular => self.shine(n, *place, sight),
                AlphaFrom::Opaque
                | AlphaFrom::Portal
                | AlphaFrom::Entity
                | AlphaFrom::Wave(_)
                | AlphaFrom::Constant(_) => steady,
            };
            [r, g, b, a]
        };
        self.places.iter().enumerate().map(color).collect()
    }

    /// `ALPHA_GEN_SPECULAR`: how corner `n`, at `place`, shines at the eye.
    fn shine(&self, n: usize, place: Vec3, sight: &Sight<'_>) -> f32 {
        const WITHOUT_NORMALS: f32 = 0.2;
        const SHARPNESS: i32 = 5;
        self.normals.get(n).map_or(WITHOUT_NORMALS, |normal| {
            let facing = sight.way_to_eye(place).dot(*normal);
            facing.powi(SHARPNESS).clamp(0.0, 1.0)
        })
    }

    /// `deformgen`: moves the corners as `deform` says.
    pub(super) fn deform(&mut self, deform: &Deform, sight: &Sight<'_>) {
        match *deform {
            Deform::Wave { spread, wave } => {
                for (place, normal) in self.places.iter_mut().zip(&self.normals) {
                    let ahead = spread * (place.x() + place.y() + place.z());
                    let by = wave.value(sight.time, ahead, sight.noise);
                    *place = place.scaled_add(by, *normal);
                }
            }
            Deform::Bulge(bulge) => {
                let (width, height, speed) = (bulge.x(), bulge.y(), bulge.z());
                let ahead = sight.time * speed / TAU;
                let corners = self.places.iter_mut().zip(&self.textures);
                for ((place, [across, _]), normal) in corners.zip(&self.normals) {
                    let by = sine(across * width / TAU + ahead) * height;
                    *place = place.scaled_add(by, *normal);
                }
            }
            Deform::Move { way, wave } => {
                let by = wave.value(sight.time, 0.0, sight.noise);
                for place in &mut self.places {
                    *place = place.scaled_add(by, way);
                }
            }
            Deform::Sprite => self.face_the_eye(sight),
            Deform::Beam => self.turn_to_the_eye(sight),
        }
    }

    /// `DEFORMV_AUTOSPRITE`.
    fn face_the_eye(&mut self, sight: &Sight<'_>) {
        /// Half of the diagonal of a square with sides of 2, turned round.
        const SIDE_OF_RADIUS: f32 = 0.707;
        if self.indices.len() < SPRITE_INDICES {
            return;
        }
        let places = self.places.as_chunks_mut::<CORNERS>().0;
        let textures = self.textures.as_chunks::<CORNERS>().0;
        for (places, textures) in places.iter_mut().zip(textures) {
            let middle = centre_of(places);
            let [first, ..] = *places;
            let radius = (first - middle).length() * SIDE_OF_RADIUS;
            let halfway =
                |axis: fn(&[f32; 2]) -> f32| textures.iter().map(axis).sum::<f32>() * QUARTER;
            let (across, down) = (halfway(|[s, _]| *s), halfway(|[_, t]| *t));
            for (place, [s, t]) in places.iter_mut().zip(textures) {
                let side = |at: f32, middle: f32| if at > middle { radius } else { -radius };
                *place = middle + sight.right * side(*s, across) - sight.up * side(*t, down);
            }
        }
    }

    /// `DEFORMV_AUTOSPRITE2`.
    fn turn_to_the_eye(&mut self, sight: &Sight<'_>) {
        if self.indices.len() < SPRITE_INDICES {
            return;
        }
        let from = self.places.clone();
        for indices in self.indices.as_chunks::<SPRITE_INDICES>().0 {
            let [a, b, c, rest @ ..] = indices.map(|n| usize::try_from(n).unwrap_or(usize::MAX));
            let at = |n: usize| from.get(n).copied().unwrap_or_default();
            let three = [at(a), at(b), at(c)];
            let is_new = |n: &&usize| !three.contains(&at(**n));
            let [first, ..] = rest;
            let last = rest.iter().rev().find(is_new).copied().unwrap_or(first);
            let quad = [a, b, c, last];
            let places = quad.map(at);
            let Some(turn) = Turn::of(places, sight) else {
                continue;
            };
            for (n, place) in quad.into_iter().zip(places) {
                if let Some(to) = self.places.get_mut(n) {
                    *to = turn.apply(place);
                }
            }
        }
    }
}

fn centre_of(places: &[Vec3; CORNERS]) -> Vec3 {
    let [a, b, c, d] = *places;
    (a + b + c + d) * QUARTER
}

/// Turns a long picture round its long side, until it faces the eye.
struct Turn {
    centre: Vec3,
    /// The axes of the picture as it is, and as it is to be: its short side, its long side and the
    /// way it faces.
    from: [Vec3; RGB],
    to: [Vec3; RGB],
}

impl Turn {
    fn of(places: [Vec3; CORNERS], sight: &Sight<'_>) -> Option<Self> {
        let [a, b, c, _] = places;
        // The diagonal is the longest of the three, so the long side is the one between.
        // Of two that are as long as each other, the later one is the short side.
        let mut sides = [c - b, c - a, b - a].map(|side| (side.dot(side), side));
        sides.sort_by(|(one, _), (other, _)| one.total_cmp(other));
        let [(_, short), (_, long), _] = sides;
        let axis = long.normalize().0;
        if axis.is_zero() {
            return None;
        }
        // The long side is square to the short one, or the short one is not of the picture's axes.
        let from = if long.dot(short) != 0.0 {
            let right = across(axis);
            let up = right.cross(axis);
            if axis.x() != 0.0 || axis.y() != 0.0 {
                [up, axis, right]
            } else {
                [right, axis, up]
            }
        } else {
            let short = short.normalize().0;
            [short, axis, short.cross(axis)]
        };
        let centre = centre_of(&places);
        let to_eye = sight.eye - centre;
        let facing = to_eye.scaled_add(-to_eye.dot(axis), axis).normalize().0;
        Some(Self {
            centre,
            from,
            to: [axis.cross(facing), axis, facing],
        })
    }

    fn apply(&self, place: Vec3) -> Vec3 {
        let away = place - self.centre;
        let axes = self.from.into_iter().zip(self.to);
        axes.fold(self.centre, |sum, (from, to)| {
            sum.scaled_add(from.dot(away), to)
        })
    }
}

/// `VVPerpendicularVector`: a way that is square to `way`.
fn across(way: Vec3) -> Vec3 {
    if way.x() != 0.0 || way.y() != 0.0 {
        Vec3::new(way.y(), -way.x(), 0.0).normalize().0
    } else if way.z() != 0.0 {
        Vec3::new(0.0, -1.0, 0.0)
    } else {
        Vec3::ZERO
    }
}

impl Moved {
    /// `tcmod`: moves each of `textures`.
    fn apply(&self, textures: &mut [[f32; 2]], sight: &Sight<'_>) {
        let time = sight.time;
        let [across, down] = match *self {
            Self::Turned(turns) => {
                let angle = turns * time;
                let (sine, cosine) = (sine(angle), sine(angle + QUARTER));
                for texture in textures {
                    let [s, t] = texture.map(|at| at - HALF);
                    *texture = [cosine * s - sine * t + HALF, cosine * t + sine * s + HALF];
                }
                return;
            }
            Self::Scaled([wide, high]) => {
                for [s, t] in textures {
                    *s *= wide;
                    *t *= high;
                }
                return;
            }
            Self::Stirred([_, size, phase, rate]) => {
                let phase = phase + time * rate;
                for texture in textures {
                    *texture = texture.map(|at| at + sine(at * size + phase) * size);
                }
                return;
            }
            Self::Stretched(wave) => {
                let by = wave.value(time, 0.0, sight.noise);
                let by = if by == 0.0 { 1.0 } else { 1.0 / by };
                for texture in textures {
                    *texture = texture.map(|at| at * by + (HALF - HALF * by));
                }
                return;
            }
            Self::Transformed([a, b, c, d, x, y]) => {
                for texture in textures {
                    let [s, t] = *texture;
                    *texture = [s * a + t * c + x, s * b + t * d + y];
                }
                return;
            }
            Self::Scrolled(speed) => speed.map(|speed| speed * time),
            Self::Paged([across, down, seconds]) => {
                let whole = [across, down].map(float_to_int);
                let [columns, rows] = whole;
                let pages = int_to_float(columns.wrapping_mul(rows));
                let turns = time / (seconds * pages);
                let page = float_to_int((turns - turns.floor()) * pages);
                let column = page.checked_rem(columns).unwrap_or(0);
                let row = page.checked_div(columns).unwrap_or(0);
                [int_to_float(column) / across, int_to_float(row) / down]
            }
        };
        for [s, t] in textures {
            *s += across;
            *t += down;
        }
    }
}
