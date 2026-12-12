// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/gl_rlight.c, R_LightPoint, RecursiveLightPoint
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_rlight.c, R_LightPoint, RecursiveLightPoint
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/gl_rlight.c, R_LightPointColor, RecursiveLightPointColor

//! The light at a point of the world, which an alias model is shaded by: GLQuake's
//! (REND-4.10), which also says how dark a place of a map is before the game draws it, and
//! QuakeSpasm's coloured one (REND-13.20) and uHexen2's (H2-28.6).

use qs_bsp::{Bsp, SURF_DRAWTILED};

/// What a light style's samples are multiplied by, `d_lightstylevalue` as an `unsigned`
/// (REND-5.4): 256 is the light as the map was lit.
pub type StyleScale<'a> = &'a dyn Fn(u8) -> u32;

/// The scale of every style before any light string is set (REND-5.2).
pub const UNSET_STYLE_SCALE: u32 = 256;

fn dot([a, b, c]: [f32; 3], [x, y, z]: [f32; 3]) -> f32 {
    a * x + b * y + c * z
}

/// `end[2] = p[2] - 2048`: how far below the point the light is looked for (REND-4.10).
const LIGHT_DEPTH: f32 = 2048.0;
/// `r >>= 8` in `RecursiveLightPoint` (REND-4.10).
const LIGHT_SHIFT: u32 = 8;
/// The style that ends a face's list of styles (BSP-9.6).
const NO_STYLE: u8 = 255;
/// The light of a map with no lighting lump (REND-4.10).
const FULL_BRIGHT: i32 = 255;
/// The world units of one lightmap sample, `ds >>= 4`.
const SAMPLE_SHIFT: u32 = 4;

/// `R_LightPoint`: the light of the first lit world surface straight below `point`, within
/// 2048 units, each style's samples scaled as `styles` says; 0 when there is none, 255 in a
/// map with no lighting lump (REND-4.10, REND-5.6).
#[must_use]
pub fn light_point(bsp: &Bsp<'_>, styles: StyleScale<'_>, point: [f32; 3]) -> i32 {
    if bsp.lighting.is_empty() {
        return FULL_BRIGHT;
    }
    let [x, y, z] = point;
    let end = [x, y, z - LIGHT_DEPTH];
    // A tree is never deeper than its node count; a cycle in a damaged one ends there.
    recursive_light_point(bsp, styles, 0, point, end, bsp.nodes.len()).map_or(0, |r| r.max(0))
}

/// `RecursiveLightPoint`: `None` for id's -1, nothing hit.
fn recursive_light_point(
    bsp: &Bsp<'_>,
    styles: StyleScale<'_>,
    child: i32,
    start: [f32; 3],
    end: [f32; 3],
    depth: usize,
) -> Option<i32> {
    // "didn't hit anything": a leaf.
    let node = bsp.nodes.get(usize::try_from(child).ok()?)?;
    let depth = depth.checked_sub(1)?;
    let plane = bsp.planes.get(node.planenum)?;
    let front = dot(start, plane.normal) - plane.dist;
    let back = dot(end, plane.normal) - plane.dist;
    let [first, second] = node.children;
    let (near, far) = if front < 0.0 {
        (second, first)
    } else {
        (first, second)
    };
    if (back < 0.0) == (front < 0.0) {
        return recursive_light_point(bsp, styles, near, start, end, depth);
    }
    let frac = front / (front - back);
    let mut mid = start;
    for ((m, s), e) in mid.iter_mut().zip(start).zip(end) {
        *m = s + (e - s) * frac;
    }
    if let Some(r) = recursive_light_point(bsp, styles, near, start, mid, depth)
        && r >= 0
    {
        return Some(r);
    }
    let faces = bsp
        .faces
        .get(node.firstface..node.firstface.saturating_add(node.numfaces))
        .unwrap_or_default();
    for face in faces {
        if face.flags & SURF_DRAWTILED != 0 {
            continue;
        }
        let Some(tex) = bsp.texinfo.get(face.texinfo) else {
            continue;
        };
        let [(sdir, sofs), (tdir, tofs)] = tex.vecs.map(axis);
        let s = truncate(dot(mid, sdir) + sofs);
        let t = truncate(dot(mid, tdir) + tofs);
        let [smin, tmin] = face.texturemins.map(i32::from);
        if s < smin || t < tmin {
            continue;
        }
        let (Some(ds), Some(dt)) = (s.checked_sub(smin), t.checked_sub(tmin)) else {
            continue;
        };
        let [sext, text] = face.extents.map(i32::from);
        if ds > sext || dt > text {
            continue;
        }
        let Some(samples) = bsp.face_samples(face) else {
            return Some(0);
        };
        let width = usize::try_from((sext >> SAMPLE_SHIFT).checked_add(1)?).ok()?;
        let height = usize::try_from((text >> SAMPLE_SHIFT).checked_add(1)?).ok()?;
        let at = usize::try_from(dt >> SAMPLE_SHIFT)
            .ok()?
            .checked_mul(width)?
            .checked_add(usize::try_from(ds >> SAMPLE_SHIFT).ok()?)?;
        let size = width.checked_mul(height)?;
        let mut r = 0_u32;
        for map in 0..face.style_count() {
            let sample = samples.get(map.checked_mul(size)?.checked_add(at)?)?;
            let style = face.styles.get(map).copied().unwrap_or(NO_STYLE);
            r = r.wrapping_add(u32::from(*sample).wrapping_mul(styles(style)));
        }
        // `r` is an `int` in id's code: the unsigned products wrap into it.
        return Some(r.cast_signed() >> LIGHT_SHIFT);
    }
    recursive_light_point(bsp, styles, far, mid, end, depth)
}

/// QuakeSpasm's `float maxdist = 8192.f; //johnfitz -- was 2048` (REND-13.20).
const COLOR_DEPTH: f32 = 8192.0;
/// "`const float nearby = 8.f;`": how far past a lit face with no samples another is still
/// taken (REND-13.20).
const NEARBY: f32 = 8.0;
/// `ds & 15`: a texel's place within its light sample (REND-13.20).
const SAMPLE_FRACTION: i32 = 15;
/// `d_lightstylevalue[...] * 1.0 / 256.0`: the style value of the light as the map was lit.
const STYLE_UNIT: f64 = 256.0;
/// `(r + g + b) * (1.0f / 3.0f)`: the grey of a colour (REND-13.20).
const THIRD: f32 = 1.0 / 3.0;
/// The channels of a colour.
const CHANNELS: usize = 3;
/// The samples a point is read between: its own, the next, the one below and the one after.
const CORNERS: usize = 4;
/// "`lpos[2] += e->model->maxs[2] * 0.5f`": how far up a black model looks again
/// (REND-13.21).
const RETRY_HEIGHT: f32 = 0.5;

/// Whose coloured light point a trace follows (REND-13.20, H2-28.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ColorPoint {
    /// QuakeSpasm's `R_LightPoint`: 8192 units down, the texel found in double precision, a
    /// lit face with no samples passed over within 8 units.
    QuakeSpasm,
    /// uHexen2's `R_LightPointColor`: 2048 units down, the texel found in float, a lit face
    /// with no samples the end of the search with no light.
    Uhexen2,
}

impl ColorPoint {
    /// How far below the point the light is looked for.
    const fn depth(self) -> f32 {
        match self {
            Self::QuakeSpasm => COLOR_DEPTH,
            Self::Uhexen2 => LIGHT_DEPTH,
        }
    }
}

/// The colour of the light at a point, QuakeSpasm's `lightcolor` after `R_LightPoint`
/// (REND-13.20) or uHexen2's after `R_LightPointColor` (H2-28.6).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LightColor {
    rgb: [f32; CHANNELS],
}

impl LightColor {
    /// A colour of `rgb`.
    #[must_use]
    pub const fn new(rgb: [f32; CHANNELS]) -> Self {
        Self { rgb }
    }

    /// Its red, green and blue.
    #[must_use]
    pub const fn rgb(self) -> [f32; CHANNELS] {
        self.rgb
    }

    /// `R_LightPoint`'s return: "`((lightcolor[0] + lightcolor[1] + lightcolor[2]) * (1.0f /
    /// 3.0f))`" as an `int` (REND-13.20).
    #[must_use]
    pub fn level(self) -> i32 {
        let [r, g, b] = self.rgb;
        truncate((r + g + b) * THIRD)
    }

    /// QuakeSpasm's `R_LightPoint`: 255 in each channel in a map with no light data, else
    /// the light of the first lit world surface below `point` within 8192 units, read between
    /// its four nearest samples from `lightdata`, the world's [`Bsp::light_data`], each
    /// style's scaled as `styles` says (REND-13.20).
    #[must_use]
    pub fn at(bsp: &Bsp<'_>, lightdata: &[u8], styles: StyleScale<'_>, point: [f32; 3]) -> Self {
        Self::traced(ColorPoint::QuakeSpasm, (bsp, lightdata), styles, point)
    }

    /// uHexen2's `R_LightPointColor`: 255 in each channel in a map with no light data, else
    /// the light of the first lit world surface below `point` within 2048 units, read between
    /// its four nearest samples from `lightdata` as QuakeSpasm's is, the texel found from the
    /// float dot product, and none when that face has no samples (H2-28.6).
    #[must_use]
    pub fn uhexen2_at(
        bsp: &Bsp<'_>,
        lightdata: &[u8],
        styles: StyleScale<'_>,
        point: [f32; 3],
    ) -> Self {
        Self::traced(ColorPoint::Uhexen2, (bsp, lightdata), styles, point)
    }

    /// The light below `point` as `engine`'s light point finds it.
    fn traced(
        engine: ColorPoint,
        (bsp, lightdata): (&Bsp<'_>, &[u8]),
        styles: StyleScale<'_>,
        point: [f32; 3],
    ) -> Self {
        if lightdata.is_empty() {
            return Self::new([f32::from(u8::MAX); CHANNELS]);
        }
        let [x, y, z] = point;
        let depth = engine.depth();
        let mut trace = ColorTrace {
            engine,
            bsp,
            lightdata,
            styles,
            origin: point,
            maxdist: depth,
            rgb: [0.0; CHANNELS],
        };
        // A tree is never deeper than its node count; a cycle in a damaged one ends there.
        trace.walk(0, point, [x, y, z - depth], bsp.nodes.len());
        Self::new(trace.rgb)
    }

    /// `R_SetupAliasLighting`'s light point for a model whose highest vertex is `top`: at
    /// `origin`, or when that is "completely black", "`if (!R_LightPoint (e->origin))`", at
    /// "`lpos[2] += e->model->maxs[2] * 0.5f`" (REND-13.21).
    #[must_use]
    pub fn for_model(
        (bsp, lightdata): (&Bsp<'_>, &[u8]),
        styles: StyleScale<'_>,
        origin: [f32; 3],
        top: f32,
    ) -> Self {
        let color = Self::at(bsp, lightdata, styles, origin);
        if color.level() != 0 {
            return color;
        }
        let [x, y, z] = origin;
        Self::at(bsp, lightdata, styles, [x, y, z + top * RETRY_HEIGHT])
    }
}

/// QuakeSpasm's `RecursiveLightPoint`'s arguments that stay the same down the walk: the ray's
/// start, `rayorg`, the shared `*maxdist` and the `color` it adds to.
struct ColorTrace<'b, 's> {
    engine: ColorPoint,
    bsp: &'b Bsp<'b>,
    lightdata: &'b [u8],
    styles: StyleScale<'s>,
    origin: [f32; 3],
    maxdist: f32,
    rgb: [f32; CHANNELS],
}

impl ColorTrace<'_, '_> {
    /// `RecursiveLightPoint`: whether a lit face was hit below `child` between `start` and
    /// `end`.
    fn walk(&mut self, child: i32, start: [f32; 3], end: [f32; 3], depth: usize) -> bool {
        let bsp = self.bsp;
        // "didn't hit anything": a leaf.
        let Some(node) = usize::try_from(child).ok().and_then(|n| bsp.nodes.get(n)) else {
            return false;
        };
        let (Some(depth), Some(plane)) = (depth.checked_sub(1), bsp.planes.get(node.planenum))
        else {
            return false;
        };
        let front = dot(start, plane.normal) - plane.dist;
        let back = dot(end, plane.normal) - plane.dist;
        let [first, second] = node.children;
        let (near, far) = if front < 0.0 {
            (second, first)
        } else {
            (first, second)
        };
        if (back < 0.0) == (front < 0.0) {
            return self.walk(near, start, end, depth);
        }
        let frac = front / (front - back);
        let mut mid = start;
        for ((m, s), e) in mid.iter_mut().zip(start).zip(end) {
            *m = s + (e - s) * frac;
        }
        if self.walk(near, start, mid, depth) {
            return true;
        }
        let faces = bsp
            .faces
            .get(node.firstface..node.firstface.saturating_add(node.numfaces))
            .unwrap_or_default();
        for face in faces {
            if face.flags & SURF_DRAWTILED != 0 {
                continue;
            }
            let (Some(tex), Some(surface)) =
                (bsp.texinfo.get(face.texinfo), bsp.planes.get(face.planenum))
            else {
                continue;
            };
            let [(sdir, sofs), (tdir, tofs)] = tex.vecs.map(axis);
            let [s, t] = match self.engine {
                // "added double casts to force 64-bit precision".
                ColorPoint::QuakeSpasm => [(sdir, sofs), (tdir, tofs)]
                    .map(|(dir, ofs)| truncate_double(dot_double(mid, dir) + f64::from(ofs))),
                // "`ds = (int) ((float) DotProduct(mid, surf->texinfo->vecs[0]) +
                // surf->texinfo->vecs[0][3]);`"
                ColorPoint::Uhexen2 => {
                    [(sdir, sofs), (tdir, tofs)].map(|(dir, ofs)| truncate(dot(mid, dir) + ofs))
                }
            };
            let [smin, tmin] = face.texturemins.map(i32::from);
            if s < smin || t < tmin {
                continue;
            }
            let (ds, dt) = (s.wrapping_sub(smin), t.wrapping_sub(tmin));
            let [sext, text] = face.extents.map(i32::from);
            if ds > sext || dt > text {
                continue;
            }
            match self.engine {
                ColorPoint::Uhexen2 => {
                    // "`if (surf->samples) { ... } return true; // success`"
                    if self.bsp.version.lightdata_start(face.lightofs).is_some() {
                        self.add_samples(face, ds, dt);
                    }
                    return true;
                }
                ColorPoint::QuakeSpasm => {}
            }
            let sfront = dot(self.origin, surface.normal) - surface.dist;
            let sback = dot(end, surface.normal) - surface.dist;
            let ([ex, ey, ez], [ox, oy, oz]) = (end, self.origin);
            let [x, y, z] = [ex - ox, ey - oy, ez - oz];
            let mut dist = sfront / (sfront - sback) * (x * x + y * y + z * z).sqrt();
            if self.bsp.version.lightdata_start(face.lightofs).is_none() {
                // A lit face with no samples: the search goes on, but no further than 8 past it.
                dist += NEARBY;
                // `q_min (*maxdist, dist)`: `((a) < (b) ? (a) : (b))`.
                self.maxdist = if self.maxdist < dist {
                    self.maxdist
                } else {
                    dist
                };
                continue;
            }
            if dist < self.maxdist {
                self.add_samples(face, ds, dt);
            }
            return true;
        }
        self.walk(far, mid, end, depth)
    }

    /// LordHavoc's "enhanced to interpolate lighting": the face's four samples about texel
    /// `(ds, dt)`, each style's scaled, blended by where the texel lies between them.
    fn add_samples(&mut self, face: &qs_bsp::Face, ds: i32, dt: i32) {
        let [sext, text] = face.extents.map(i32::from);
        let width = (sext >> SAMPLE_SHIFT).wrapping_add(1);
        let size = width.wrapping_mul((text >> SAMPLE_SHIFT).wrapping_add(1));
        let at = (dt >> SAMPLE_SHIFT)
            .wrapping_mul(width)
            .wrapping_add(ds >> SAMPLE_SHIFT);
        let corners = [0, 1, width, width.wrapping_add(1)];
        // r00, r01, r10, r11 and their greens and blues: `int`s each style's float adds to.
        let mut sums = [[0_i32; CHANNELS]; CORNERS];
        for map in 0..face.style_count() {
            let style = face.styles.get(map).copied().unwrap_or(NO_STYLE);
            let scale = style_scale((self.styles)(style));
            let first = i32::try_from(map).unwrap_or(i32::MAX).wrapping_mul(size);
            for (sum, corner) in sums.iter_mut().zip(corners) {
                let sample = self.sample(face, first.wrapping_add(at).wrapping_add(corner));
                for (channel, byte) in sum.iter_mut().zip(sample) {
                    *channel = truncate(float_of(*channel) + f32::from(byte) * scale);
                }
            }
        }
        let (sfrac, tfrac) = (ds & SAMPLE_FRACTION, dt & SAMPLE_FRACTION);
        let between = |a: i32, b: i32, frac: i32| {
            (b.wrapping_sub(a).wrapping_mul(frac) >> SAMPLE_SHIFT).wrapping_add(a)
        };
        let [s00, s01, s10, s11] = sums;
        for (channel, out) in self.rgb.iter_mut().enumerate() {
            let get = |sum: [i32; CHANNELS]| sum.get(channel).copied().unwrap_or(0);
            let top = between(get(s00), get(s01), sfrac);
            let bottom = between(get(s10), get(s11), sfrac);
            *out += float_of(between(top, bottom, tfrac));
        }
    }

    /// The colour of sample `index` from the face's first, "`lightdata + (lofs * 3)`" (or the
    /// version's start, BSP-22.3, BSP-25.6) and three bytes a sample on; 0 past the samples,
    /// where QuakeSpasm reads whatever follows.
    fn sample(&self, face: &qs_bsp::Face, index: i32) -> [u8; CHANNELS] {
        self.bsp
            .version
            .lightdata_start(face.lightofs)
            .zip(usize::try_from(index).ok())
            .and_then(|(start, index)| start.checked_add(index.checked_mul(CHANNELS)?))
            .and_then(|at| self.lightdata.get(at..at.checked_add(CHANNELS)?))
            .and_then(|triple| <[u8; CHANNELS]>::try_from(triple).ok())
            .unwrap_or([0; CHANNELS])
    }
}

/// `(float) d_lightstylevalue[...] * 1.0 / 256.0` in double, stored in the float `scale`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec REND-13.20: the double quotient is stored in the float scale"
)]
fn style_scale(value: u32) -> f32 {
    (f64::from(value) / STYLE_UNIT) as f32
}

/// An `int` as C converts it to a float.
#[expect(
    clippy::cast_precision_loss,
    reason = "spec REND-13.20: C converts the int sum to float to add to it"
)]
fn float_of(value: i32) -> f32 {
    value as f32
}

/// `DoublePrecisionDotProduct`.
fn dot_double([a, b, c]: [f32; 3], [x, y, z]: [f32; 3]) -> f64 {
    f64::from(a) * f64::from(x) + f64::from(b) * f64::from(y) + f64::from(c) * f64::from(z)
}

/// C's double to int conversion, toward zero, pinned to `i32` as [`truncate`] is.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec REND-13.20: (int) of the double dot product truncates toward zero"
)]
fn truncate_double(value: f64) -> i32 {
    value as i32
}

/// A texinfo vector as its direction and its offset.
const fn axis([x, y, z, offset]: [f32; 4]) -> ([f32; 3], f32) {
    ([x, y, z], offset)
}

/// C's float to int conversion, toward zero (REND-4.10); a value past `i32` is out of every
/// surface's extents, so it is pinned to the nearer end.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec REND-4.10: id assigns the float to an int, which truncates toward zero"
)]
fn truncate(value: f32) -> i32 {
    value as i32
}

#[cfg(test)]
pub(crate) mod tests;
