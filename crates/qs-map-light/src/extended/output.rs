// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997  Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: light/write.cc, LightFace_ScaleAndClamp, Lightsurf_HasColor, Lightmap_AvgBrightness, Lightmap_MaxBrightness, CalculateLightmapStyles, HighlightSeams, BoxBlurImage, FloodFillTransparent, IntegerDownsampleImage, LightmapColorsToGLMVector, LightmapNormalsToGLMVector, WriteSingleLightmap

//! A face's lightmaps as bytes (LIGHT-18): each sample scaled and clamped, the styles kept
//! and their order, hidden samples filled from those beside them, the samples of a luxel
//! averaged, and each luxel's colour and grey byte.

use super::math::{brightness, count_of};
use crate::extended::keys::World;
use crate::extended::math::{add, scale};
use crate::extended::options::Switch;
use crate::extended::points::Patch;
use crate::extended::shade::{Lightmap, Lightmaps};
use crate::face::float_of;
use crate::{AXES, LightWarning, Notice, Rgb, Sampling, Vec3};

/// `LIGHT_EQUAL_EPSILON`: how far apart two channels are for a sample to have a colour
/// (LIGHT-18.12).
const EQUAL_EPSILON: f32 = 0.001;
/// A lightmap no sample of which is this bright is not kept (LIGHT-18.13).
const DIMMEST_KEPT: f32 = 1.0;
/// `INVALID_LIGHTSTYLE_OLD`: the highest style a face's lightmap is kept for, whether or not
/// the face has a BSPX entry (LIGHT-18.13).
const HIGHEST_KEPT: i32 = 255;
/// The brightest a channel is written.
const BRIGHTEST: f32 = 255.0;
/// `-highlightseams`' red.
const SEAM: Vec3 = [BRIGHTEST, 0.0, 0.0];

/// A sample's colour and whether it was seen: a hidden one takes no part in an average
/// until it is filled.
#[derive(Clone, Copy)]
struct Texel {
    colour: Vec3,
    seen: bool,
}

/// A channel as the byte C's conversion makes of it: cut to a whole number.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "spec LIGHT-18.5: ericw-tools stores each channel in a byte, truncating"
)]
const fn byte_of(value: f32) -> u8 {
    value as u8
}

/// `HighlightSeams`, `-highlightseams`: each hidden texel drawn red, as if seen
/// (LIGHT-9.12).
fn highlight_seams(texels: &mut [Texel]) {
    for texel in texels.iter_mut().filter(|texel| !texel.seen) {
        *texel = Texel {
            colour: SEAM,
            seen: true,
        };
    }
}

/// `BoxBlurImage`, `-soft`: each texel the mean of the seen ones within `radius` of it, the
/// kernel's places past the edge read at the edge; with none seen, the mean of all, and the
/// texel hidden (LIGHT-9.12).
fn box_blur(texels: &[Texel], width: usize, height: usize, radius: usize) -> Vec<Texel> {
    let mut out = Vec::with_capacity(texels.len());
    let clamp = |at: usize, offset: usize, len: usize| {
        at.saturating_add(offset)
            .saturating_sub(radius)
            .min(len.saturating_sub(1))
    };
    let span = radius.saturating_mul(2);
    for y in 0..height {
        for x in 0..width {
            let (mut seen_sum, mut seen_weight) = ([0.0_f32; AXES], 0.0_f32);
            let (mut all_sum, mut all_weight) = ([0.0_f32; AXES], 0.0_f32);
            for dy in 0..=span {
                for dx in 0..=span {
                    let (sx, sy) = (clamp(x, dx, width), clamp(y, dy, height));
                    let Some(texel) = texels.get(sy.saturating_mul(width).saturating_add(sx))
                    else {
                        continue;
                    };
                    all_sum = add(all_sum, texel.colour);
                    all_weight += 1.0;
                    if texel.seen {
                        seen_sum = add(seen_sum, texel.colour);
                        seen_weight += 1.0;
                    }
                }
            }
            out.push(if seen_weight > 0.0 {
                Texel {
                    colour: seen_sum.map(|c| c / seen_weight),
                    seen: true,
                }
            } else {
                Texel {
                    colour: all_sum.map(|c| c / all_weight),
                    seen: false,
                }
            });
        }
    }
    out
}

/// `FloodFillTransparent`: each hidden texel given the mean of the seen ones about it, row by
/// row, a filled one counting as seen at once, until none is hidden or all are (LIGHT-18.3).
fn flood_fill(texels: &mut [Texel], width: usize, height: usize) {
    loop {
        let mut hidden = 0_usize;
        for y in 0..height {
            for x in 0..width {
                let at = y.saturating_mul(width).saturating_add(x);
                if texels.get(at).is_none_or(|texel| texel.seen) {
                    continue;
                }
                let mut sum = [0.0; AXES];
                let mut seen = 0_usize;
                for ny in y.saturating_sub(1)..=y.saturating_add(1).min(height.saturating_sub(1)) {
                    for nx in x.saturating_sub(1)..=x.saturating_add(1).min(width.saturating_sub(1))
                    {
                        let beside = texels.get(ny.saturating_mul(width).saturating_add(nx));
                        if let Some(beside) = beside.filter(|texel| texel.seen) {
                            sum = add(sum, beside.colour);
                            seen = seen.saturating_add(1);
                        }
                    }
                }
                if seen == 0 {
                    hidden = hidden.saturating_add(1);
                } else if let Some(texel) = texels.get_mut(at) {
                    *texel = Texel {
                        colour: scale(sum, 1.0 / count_of(seen)),
                        seen: true,
                    };
                }
            }
        }
        if hidden == 0 || hidden == texels.len() {
            return;
        }
    }
}

/// `IntegerDownsampleImage`: each luxel the mean of its `factor` by `factor` samples that
/// were seen, or of them all when none was (LIGHT-18.4).
fn downsample(texels: &[Texel], width: usize, height: usize, factor: usize) -> Vec<Vec3> {
    if factor <= 1 {
        return texels.iter().map(|texel| texel.colour).collect();
    }
    let (out_width, out_height) = (
        width.checked_div(factor).unwrap_or(0),
        height.checked_div(factor).unwrap_or(0),
    );
    let mut out = Vec::with_capacity(out_width.saturating_mul(out_height));
    for y in 0..out_height {
        for x in 0..out_width {
            let (mut seen_sum, mut seen) = ([0.0; AXES], 0_usize);
            let (mut all_sum, mut all) = ([0.0; AXES], 0_usize);
            for dy in 0..factor {
                for dx in 0..factor {
                    let (sx, sy) = (
                        x.saturating_mul(factor).saturating_add(dx),
                        y.saturating_mul(factor).saturating_add(dy),
                    );
                    if sx >= width || sy >= height {
                        continue;
                    }
                    let Some(texel) = texels.get(sy.saturating_mul(width).saturating_add(sx))
                    else {
                        continue;
                    };
                    all_sum = add(all_sum, texel.colour);
                    all = all.saturating_add(1);
                    if texel.seen {
                        seen_sum = add(seen_sum, texel.colour);
                        seen = seen.saturating_add(1);
                    }
                }
            }
            out.push(if seen > 0 {
                scale(seen_sum, 1.0 / count_of(seen))
            } else {
                scale(all_sum, 1.0 / count_of(all))
            });
        }
    }
    out
}

/// Whether a lightmap none of whose samples is as bright as 1 is kept: it is when HDR
/// lighting is written (LIGHT-18.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dim {
    Dropped,
    Kept,
}

/// What one face may keep (`CalculateLightmapStyles`, LIGHT-18.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Keep {
    /// The most styles: `-facestyles`, held to what the face's BSPX entry holds, or to the
    /// BSP's four.
    pub(crate) styles: usize,
    /// The highest style the face could have, named when one is past it: 65535 with a BSPX
    /// entry, else 255.
    pub(crate) named: u16,
    /// How what does not fit is told of.
    pub(crate) notice: Notice,
    pub(crate) dim: Dim,
}

/// One style's lightmap finished: its style and each luxel's colour, row by row, before it
/// is cut to bytes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Styled {
    pub(crate) style: u16,
    pub(crate) luxels: Vec<Vec3>,
    /// Each luxel's direction to its light, the mean of its seen samples', neither filled
    /// nor blurred (LIGHT-18.14).
    pub(crate) directions: Vec<Vec3>,
    /// With a lightmap over the world, the colours of its lightmap at 16 texels a luxel,
    /// read from the samples as they are (LIGHT-18.18); else nothing.
    pub(crate) vanilla: Vec<Vec3>,
}

/// A lit face: the lightmaps it keeps, its size, and whether any of its samples has a colour.
pub(crate) struct Finished {
    /// The lightmaps, the brightest on average first.
    pub(crate) styles: Vec<Styled>,
    /// The lightmaps' size in luxels.
    pub(crate) width: usize,
    pub(crate) height: usize,
    /// Their size at 16 texels a luxel (LIGHT-18.8).
    pub(crate) vanilla: [usize; 2],
    /// The size of a luxel in texels.
    pub(crate) luxel: f32,
    /// The axes its directions are written along (LIGHT-18.14).
    pub(crate) lux_axes: [Vec3; AXES],
    /// With a lightmap over the world, the world to its s and t, for `DECOUPLED_LM`
    /// (LIGHT-18.18).
    pub(crate) world_to_lightmap: Option<[[f32; 4]; 2]>,
    pub(crate) coloured: bool,
    /// What finishing the face warned of: a style or a number of styles past what it holds.
    pub(crate) warnings: Vec<LightWarning>,
}

impl Lightmaps {
    /// `FinishLightmapSurface`, `CalculateLightmapStyles` and the colours of
    /// `WriteSingleLightmap`: the lightmaps of `patch` that `keep` keeps, finished
    /// (LIGHT-18).
    pub(crate) fn finish(
        self,
        world: &World,
        patch: &Patch,
        sampling: Sampling,
        keep: Keep,
    ) -> Finished {
        let mut lightmaps = self;
        let mut coloured = false;
        for lightmap in &mut lightmaps.all {
            for colour in &mut lightmap.samples {
                *colour = world.scaled_and_clamped(*colour, patch.maxlight, patch.lightcolorscale);
                coloured |= (colour[0] - colour[1]).abs() > EQUAL_EPSILON
                    || (colour[0] - colour[2]).abs() > EQUAL_EPSILON;
            }
        }
        // The styles kept: those a light reached up to 255, with a sample of brightness 1 or
        // more unless HDR is written, the brightest on average first, the later of two as
        // bright before the earlier.
        let mut kept: Vec<(f32, usize, u16, &Lightmap)> = Vec::new();
        let mut warnings = Vec::new();
        for (index, lightmap) in lightmaps.all.iter().enumerate() {
            let Some(style) = lightmap.style else {
                continue;
            };
            let Some(style) = u16::try_from(style).ok().filter(|_| style <= HIGHEST_KEPT) else {
                warnings.push(LightWarning::StyleIdOverflow {
                    max: keep.named,
                    notice: keep.notice,
                });
                continue;
            };
            let mut most = 0.0_f32;
            let mut total = 0.0_f32;
            for &colour in &lightmap.samples {
                let bright = brightness(colour);
                most = most.max(bright);
                total += bright;
            }
            if keep.dim == Dim::Dropped && most < DIMMEST_KEPT {
                continue;
            }
            kept.push((
                total / count_of(lightmap.samples.len()),
                index,
                style,
                lightmap,
            ));
        }
        kept.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
        if kept.len() > keep.styles {
            warnings.push(LightWarning::StylesOverflow {
                max: keep.styles,
                notice: keep.notice,
            });
        }
        kept.truncate(keep.styles);
        let factor = sampling.per_luxel();
        let radius = world.light.soft_radius();
        let mut styles = Vec::with_capacity(kept.len());
        for (_, _, style, lightmap) in kept {
            let mut texels: Vec<Texel> = lightmap
                .samples
                .iter()
                .zip(&patch.samples)
                .map(|(&colour, sample)| Texel {
                    colour,
                    seen: !sample.occluded,
                })
                .collect();
            if world.light.has(Switch::HighlightSeams) {
                highlight_seams(&mut texels);
            }
            flood_fill(&mut texels, patch.width, patch.height);
            if radius > 0 {
                texels = box_blur(&texels, patch.width, patch.height, radius);
            }
            let directions: Vec<Texel> = lightmap
                .directions
                .iter()
                .zip(&patch.samples)
                .map(|(&colour, sample)| Texel {
                    colour,
                    seen: !sample.occluded,
                })
                .collect();
            styles.push(Styled {
                style,
                luxels: downsample(&texels, patch.width, patch.height, factor),
                directions: downsample(&directions, patch.width, patch.height, factor),
                vanilla: patch
                    .vanilla_in_own
                    .iter()
                    .map(|&at| patch.bilinear(&lightmap.samples, at))
                    .collect(),
            });
        }
        Finished {
            styles,
            width: patch.extents.width(),
            height: patch.extents.height(),
            vanilla: patch.vanilla,
            luxel: patch.luxel,
            lux_axes: patch.extents.lux_axes(),
            world_to_lightmap: patch.extents.world_to_lightmap(),
            coloured,
            warnings,
        }
    }
}

impl Patch {
    /// `WriteSingleLightmap_FromDecoupled`'s colour at `at` in a lightmap over the world: its
    /// samples, `width` across, read at `at` times the samples a luxel takes, cut to whole
    /// numbers toward 0 as an `int` cast cuts them, and mixed with the next each way by the rest;
    /// a sample past an edge is the edge's (LIGHT-18.18).
    fn bilinear(&self, samples: &[Vec3], at: [f32; 2]) -> Vec3 {
        let extra = count_of(self.per_luxel);
        let [x, y] = at.map(|c| c * extra);
        let (whole_x, whole_y) = (truncated(x), truncated(y));
        let (frac_x, frac_y) = (x - float_of(whole_x), y - float_of(whole_y));
        let last = |size: usize| i32::try_from(size).map_or(i32::MAX, |n| n.saturating_sub(1));
        let tex = |x: i32, y: i32| {
            let x = usize::try_from(x.clamp(0, last(self.width).max(0))).unwrap_or(0);
            let y = usize::try_from(y.clamp(0, last(self.height).max(0))).unwrap_or(0);
            samples
                .get(y.saturating_mul(self.width).saturating_add(x))
                .copied()
                .unwrap_or_default()
        };
        let mix = |a: Vec3, b: Vec3, by: f32| add(scale(a, 1.0 - by), scale(b, by));
        let next = |n: i32| n.saturating_add(1);
        mix(
            mix(tex(whole_x, whole_y), tex(next(whole_x), whole_y), frac_x),
            mix(
                tex(whole_x, next(whole_y)),
                tex(next(whole_x), next(whole_y)),
                frac_x,
            ),
            frac_y,
        )
    }
}

/// A coordinate cut to a whole number toward 0, as C's cast to `int` cuts it.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec LIGHT-18.18: ericw-tools casts the coordinate to int"
)]
const fn truncated(value: f32) -> i32 {
    value as i32
}

/// A luxel's colour as bytes, scaled down when a channel is past 255, and its grey byte, the
/// brightest channel (LIGHT-18.5).
pub(crate) fn bytes_of(colour: Vec3) -> (Rgb, u8) {
    let most = |c: Vec3| c[0].max(c[1]).max(c[2]);
    let mut colour = colour;
    let brightest = most(colour);
    if brightest > BRIGHTEST {
        colour = scale(colour, BRIGHTEST / brightest);
    }
    (
        colour.map(byte_of),
        byte_of(most(colour).clamp(0.0, BRIGHTEST)),
    )
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::float_cmp,
        reason = "test code: the values are exact in single precision"
    )]

    use super::*;

    const fn texel(value: f32, seen: bool) -> Texel {
        Texel {
            colour: [value; 3],
            seen,
        }
    }

    // spec LIGHT-9.12: -highlightseams draws each hidden sample red, as if seen.
    #[test]
    fn seams_are_drawn_red() {
        let mut texels = [texel(10.0, true), texel(0.0, false)];
        highlight_seams(&mut texels);
        assert_eq!(texels[0].colour, [10.0; 3]);
        assert_eq!(texels[1].colour, [255.0, 0.0, 0.0]);
        assert!(texels[1].seen);
    }

    // spec LIGHT-9.12: -soft makes each sample the mean of the seen ones within its radius,
    // the edge read past the edge; with none seen, the mean of all, still hidden.
    #[test]
    fn soft_blurs_by_the_seen_samples_within_the_radius() {
        let row = [texel(0.0, true), texel(30.0, true), texel(90.0, false)];
        let blurred = box_blur(&row, 3, 1, 1);
        let values: Vec<(f32, bool)> = blurred.iter().map(|t| (t.colour[0], t.seen)).collect();
        // The first: itself twice (the edge) and 30, seen; the last: 30 and the edge twice,
        // its own two hidden, so 30.
        assert_eq!(values, [(10.0, true), (15.0, true), (30.0, true)]);
        let hidden = [texel(6.0, false), texel(12.0, false)];
        let blurred: Vec<(f32, bool)> = box_blur(&hidden, 2, 1, 1)
            .iter()
            .map(|t| (t.colour[0], t.seen))
            .collect();
        assert_eq!(blurred, [(8.0, false), (10.0, false)]);
        let unblurred: Vec<f32> = box_blur(&row, 3, 1, 0)
            .iter()
            .map(|t| t.colour[0])
            .collect();
        assert_eq!(unblurred, [0.0, 30.0, 90.0]);
    }

    // spec LIGHT-18.3: a hidden sample takes the mean of the seen samples about it, and once
    // filled counts as seen for those after it.
    #[test]
    fn hidden_samples_are_filled_from_those_beside_them() {
        let mut row = [
            texel(90.0, true),
            texel(0.0, false),
            texel(0.0, false),
            texel(30.0, true),
        ];
        flood_fill(&mut row, 4, 1);
        let values: Vec<f32> = row.iter().map(|t| t.colour[0]).collect();
        // The second is the first's 90; the third is the mean of that 90 and the last's 30.
        assert_eq!(values, [90.0, 90.0, 60.0, 30.0]);
        assert!(row.iter().all(|t| t.seen));
        let mut none = [texel(5.0, false), texel(7.0, false)];
        flood_fill(&mut none, 2, 1);
        assert!(none.iter().all(|t| !t.seen), "nothing seen fills nothing");
        let mut far = [
            texel(0.0, false),
            texel(0.0, false),
            texel(0.0, false),
            texel(8.0, true),
        ];
        flood_fill(&mut far, 4, 1);
        assert!(far.iter().all(|t| t.seen && t.colour[0] == 8.0));
    }

    // spec LIGHT-18.4: a luxel is the mean of its samples that were seen, or of all of them
    // when none was.
    #[test]
    fn a_luxel_is_the_mean_of_its_seen_samples() {
        let texels = [
            texel(10.0, true),
            texel(20.0, true),
            texel(40.0, false),
            texel(40.0, false),
            texel(30.0, true),
            texel(100.0, false),
            texel(80.0, false),
            texel(40.0, false),
        ];
        let out = downsample(&texels, 4, 2, 2);
        assert_eq!(out, [[20.0; 3], [50.0; 3]]);
        assert_eq!(downsample(&texels, 4, 2, 1).len(), 8);
    }

    // spec LIGHT-18.5: a channel past 255 scales the colour down to it; each channel is cut
    // to a byte, and the grey byte is the brightest.
    #[test]
    fn a_luxels_bytes_are_cut_and_the_grey_is_the_brightest() {
        assert_eq!(bytes_of([10.9, 20.2, 5.0]), ([10, 20, 5], 20));
        assert_eq!(bytes_of([510.0, 255.0, 0.0]), ([255, 127, 0], 255));
        assert_eq!(bytes_of([0.0; 3]), ([0; 3], 0));
    }
}
