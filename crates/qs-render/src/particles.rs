// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2005-2012 O.Sezer <sezero@users.sourceforge.net>
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/r_part.c, R_DrawParticles
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/gl_rmisc.c, R_InitParticleTexture
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/r_part.c, R_DrawParticles
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/gl_rmisc.c, R_InitParticleTexture
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/gl_vidsdl.c, VID_InitPalette

//! Particles as GLQuake and Hexen II's GL build draw them (PART-3.2, H2-19.12 to H2-19.14):
//! one triangle each, with the particle texture, in the particle's colour, scaled up with its
//! distance "to keep particles from disapearing".

use qs_client::{ParticleShade, ParticleSprite, ParticleTexture, SceneParticle};

use crate::mesh::{Image, Palette};
use crate::sprite::Eye;
use crate::vector::{add, scale, sub};
use crate::{CHANNEL_MAX, RGBA_BYTES};

/// `VectorScale (vup, 1.5, up)`: the triangle's side along each axis (PART-3.2).
const SIDE: f32 = 1.5;
/// `if (scale < 20) scale = 1`: nearer than this a particle is drawn at scale 1 (PART-3.2).
const NEAR: f32 = 20.0;
/// `scale = 1 + scale * 0.004` (PART-3.2).
const GROWTH: f32 = 0.004;
/// The side of `dottexture` (REND-7, `R_InitParticleTexture`).
const DOT_SIDE: usize = 8;
/// `dottexture[8][8]`: the particle's shape, 1 where it is drawn.
const DOT_TEXTURE: [[u8; DOT_SIDE]; DOT_SIDE] = [
    [0, 1, 1, 0, 0, 0, 0, 0],
    [1, 1, 1, 1, 0, 0, 0, 0],
    [1, 1, 1, 1, 0, 0, 0, 0],
    [0, 1, 1, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0],
];

/// The side of Hexen II's `dottexture` (H2-19.13).
const H2_DOT_SIDE: usize = 16;
/// Hexen II's `dottexture[16][16]`: a dot and three flakes, one in each quarter (H2-19.13).
const H2_DOT_TEXTURE: [[u8; H2_DOT_SIDE]; H2_DOT_SIDE] = [
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0],
    [0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 0],
    [0, 1, 0, 1, 1, 1, 0, 1, 0, 0, 0, 1, 1, 1, 1, 0],
    [0, 0, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 1, 1, 0, 0],
    [0, 1, 0, 1, 1, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 0, 1, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 1, 1, 0, 1, 0],
    [0, 0, 0, 1, 0, 0, 0, 0, 1, 1, 1, 1, 1, 0, 1, 0],
    [0, 1, 1, 1, 0, 0, 0, 0, 1, 1, 0, 1, 1, 0, 1, 0],
    [0, 0, 1, 1, 1, 0, 0, 0, 0, 1, 1, 1, 0, 1, 0, 0],
    [0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
];
/// Quake's corners: the whole texture (PART-3.2).
const QUAKE_CORNERS: [[f32; 2]; TRIANGLE_CORNERS] = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
/// Hexen II's `ptex_coord`: the corners of the dot and of the three flakes (H2-19.13).
const H2_CORNERS: [[[f32; 2]; TRIANGLE_CORNERS]; 4] = [
    [[1.0, 0.0], [1.0, 0.5], [0.5, 0.0]],
    [[0.0, 1.0], [0.5, 1.0], [0.0, 0.5]],
    [[0.0, 0.0], [0.815, 0.0], [0.0, 0.815]],
    [[1.0, 1.0], [1.0, 0.18], [0.18, 1.0]],
];
/// The snowflake counts from which each of the three flakes is drawn, the largest first, with
/// its corners' index in [`H2_CORNERS`]; a smaller flake takes the dot's (H2-19.12).
const FLAKES: [(u8, usize); 3] = [(69, 3), (40, 2), (30, 1)];
/// `p->count/10`: a snowflake's base scale is its count in tens (H2-19.12).
const FLAKE_SCALE_DIVISOR: u8 = 10;
/// `ColorIndex`: the palette colour of each sixteen of `d_8to24TranslucentTable` (H2-19.14).
const TRANSLUCENT_COLORS: [u8; 16] = [
    0, 31, 47, 63, 79, 95, 111, 127, 143, 159, 175, 191, 199, 207, 223, 231,
];
/// `ColorPercent`: the alphas, entry `p` of a sixteen taking `ColorPercent[15 - p]` (H2-19.14).
const TRANSLUCENT_ALPHAS: [u8; 16] = [
    25, 51, 76, 102, 114, 127, 140, 153, 165, 178, 191, 204, 216, 229, 237, 247,
];
/// A translucent colour's sixteen is its high four bits, its alpha its low four (H2-19.14).
const TRANSLUCENT_ROW_SHIFT: u8 = 4;
/// The low four bits of a translucent colour.
const TRANSLUCENT_ALPHA_MASK: u8 = 0x0f;

/// One corner of a particle's triangle on the GPU.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleVertex {
    /// Its position in the map.
    pub position: [f32; 3],
    /// Its coordinates in the particle texture.
    pub texture: [f32; 2],
    /// The particle's colour, RGBA 0 to 1.
    pub color: [f32; 4],
}

/// A frame's particles: their triangles, and the texture they are drawn with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticleFrame {
    /// Each particle's triangle.
    pub vertices: Vec<ParticleVertex>,
    /// The texture of every view's particles (PART-3.2, H2-19.13).
    pub texture: ParticleTexture,
}

/// A particle's triangle's corners.
const TRIANGLE_CORNERS: usize = 3;

/// `R_InitParticleTexture`: the particle texture of `kind`, white with its `dottexture` as its
/// alpha; the table is read `dottexture[x][y]` into `data[y][x]`, so it is transposed
/// (PART-3.2, H2-19.13).
#[must_use]
pub(crate) fn particle_texture(kind: ParticleTexture) -> Image {
    match kind {
        ParticleTexture::Quake => dot_image(&DOT_TEXTURE),
        ParticleTexture::Hexen2 => dot_image(&H2_DOT_TEXTURE),
    }
}

/// A square `dottexture` as `R_InitParticleTexture` uploads it.
fn dot_image<const SIDE: usize>(dots: &[[u8; SIDE]; SIDE]) -> Image {
    let mut rgba = Vec::with_capacity(SIDE.saturating_mul(SIDE).saturating_mul(RGBA_BYTES));
    for y in 0..SIDE {
        for x in 0..SIDE {
            let alpha = dots.get(x).and_then(|row| row.get(y)).copied().unwrap_or(0);
            rgba.extend([
                CHANNEL_MAX,
                CHANNEL_MAX,
                CHANNEL_MAX,
                alpha.saturating_mul(CHANNEL_MAX),
            ]);
        }
    }
    Image::square(SIDE, rgba)
}

impl Palette {
    /// `R_DrawParticles`' triangles for `particles` seen from `eye`, each in its colour, with
    /// the corners of `texture` its sprite takes (PART-3.2, H2-19.12, H2-19.13).
    #[must_use]
    pub(crate) fn particle_triangles(
        &self,
        particles: &[SceneParticle],
        texture: ParticleTexture,
        eye: &Eye,
    ) -> Vec<ParticleVertex> {
        let up = scale(eye.up, SIDE);
        let right = scale(eye.right, SIDE);
        let mut out = Vec::with_capacity(particles.len().saturating_mul(TRIANGLE_CORNERS));
        for particle in particles {
            let (base, corners) = match (texture, particle.sprite) {
                (ParticleTexture::Quake, _) => (1.0, QUAKE_CORNERS),
                (ParticleTexture::Hexen2, ParticleSprite::Dot) => (1.0, H2_CORNERS[0]),
                (ParticleTexture::Hexen2, ParticleSprite::Flake(count)) => {
                    let flake = FLAKES
                        .iter()
                        .find(|(from, _)| count >= *from)
                        .map_or(0, |(_, flake)| *flake);
                    (
                        f32::from(count.checked_div(FLAKE_SCALE_DIVISOR).unwrap_or(0)),
                        H2_CORNERS.get(flake).copied().unwrap_or(H2_CORNERS[0]),
                    )
                }
            };
            // "hack a scale up to keep particles from disapearing"
            let distance = {
                let d = sub(particle.origin.get(), eye.origin);
                d[0] * eye.forward[0] + d[1] * eye.forward[1] + d[2] * eye.forward[2]
            };
            let scale_by = if distance < NEAR {
                base
            } else {
                base + distance * GROWTH
            };
            let rgba = match particle.shade {
                ParticleShade::Palette => self.rgba(particle.color),
                ParticleShade::Translucent => self.translucent(particle.color),
            };
            let color = rgba.map(|c| f32::from(c) / f32::from(CHANNEL_MAX));
            let [first, second, third] = corners;
            let corner = |position, texture| ParticleVertex {
                position,
                texture,
                color,
            };
            out.extend([
                corner(particle.origin.get(), first),
                corner(add(particle.origin.get(), scale(up, scale_by)), second),
                corner(add(particle.origin.get(), scale(right, scale_by)), third),
            ]);
        }
        out
    }

    /// `d_8to24TranslucentTable[color]`: the palette colour of `ColorIndex[color / 16]` with
    /// the alpha `ColorPercent[15 - color % 16]` (H2-19.14).
    pub(crate) fn translucent(&self, color: u8) -> [u8; 4] {
        let row = usize::from(color >> TRANSLUCENT_ROW_SHIFT);
        let step =
            usize::from(TRANSLUCENT_ALPHA_MASK.saturating_sub(color & TRANSLUCENT_ALPHA_MASK));
        let index = TRANSLUCENT_COLORS.get(row).copied().unwrap_or(0);
        let [r, g, b, _] = self.rgba(index);
        let alpha = TRANSLUCENT_ALPHAS.get(step).copied().unwrap_or(0);
        [r, g, b, alpha]
    }

    /// `TEX_SPECIAL_TRANS`'s colour of a skin's `color` (H2-22.7): "`ColorIndex[p>>4]`" over
    /// "`ColorPercent[p&15]`", the alphas the other way round from the particles'.
    pub(crate) fn special_trans(&self, color: u8) -> [u8; 4] {
        let row = usize::from(color >> TRANSLUCENT_ROW_SHIFT);
        let step = usize::from(color & TRANSLUCENT_ALPHA_MASK);
        let index = TRANSLUCENT_COLORS.get(row).copied().unwrap_or(0);
        let [r, g, b, _] = self.rgba(index);
        let alpha = TRANSLUCENT_ALPHAS.get(step).copied().unwrap_or(0);
        [r, g, b, alpha]
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        reason = "test code: a failed unwrap or index is a failed test"
    )]

    use qs_client::{ParticleShade, ParticleSprite, ParticleTexture, SceneParticle};
    use qs_units::Vec3;

    use super::particle_texture;
    use crate::mesh::Palette;
    use crate::sprite::Eye;

    fn palette() -> Palette {
        let bytes: Vec<u8> = (0..=255_u8).flat_map(|i| [i, 1, 0]).collect();
        Palette::read(&bytes).unwrap()
    }

    fn eye() -> Eye {
        Eye {
            origin: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            right: [0.0, -1.0, 0.0],
            up: [0.0, 0.0, 1.0],
        }
    }

    // spec PART-3.2: the particle texture is white with `dottexture` as its alpha, read
    // transposed
    #[test]
    fn the_particle_texture_is_the_dot_transposed() {
        let image = particle_texture(ParticleTexture::Quake);
        assert_eq!((image.width, image.height), (8, 8));
        let alpha = |x: usize, y: usize| image.rgba[(y * 8 + x) * 4 + 3];
        assert_eq!(&image.rgba[..4], [255, 255, 255, 0]);
        // dottexture[0][1] = 1 goes to data[1][0]: x 0, y 1. The dot is symmetric, so the
        // transposition shows only in the reading.
        assert_eq!(alpha(0, 1), 255);
        assert_eq!(alpha(1, 0), 255);
        assert_eq!(alpha(3, 1), 255);
        assert_eq!(alpha(3, 0), 0);
        assert_eq!(alpha(0, 3), 0);
        assert_eq!(alpha(4, 1), 0);
        assert_eq!(alpha(7, 7), 0);
    }

    // spec PART-3.2: one triangle at the origin, up and right by 1.5 times the scale, which
    // is 1 within 20 units of the eye and grows by 0.004 a unit beyond
    #[test]
    fn a_particle_is_a_triangle_that_grows_with_distance() {
        let particles = [
            SceneParticle {
                origin: Vec3::new(10.0, 0.0, 0.0),
                color: 9,
                ..SceneParticle::default()
            },
            SceneParticle {
                origin: Vec3::new(100.0, 5.0, 5.0),
                color: 250,
                ..SceneParticle::default()
            },
        ];
        let out = palette().particle_triangles(&particles, ParticleTexture::Quake, &eye());
        assert_eq!(out.len(), 6);
        let positions: Vec<[f32; 3]> = out.iter().map(|v| v.position).collect();
        assert_eq!(
            positions[..3],
            [[10.0, 0.0, 0.0], [10.0, 0.0, 1.5], [10.0, -1.5, 0.0]]
        );
        // 100 along the forward: 1 + 0.4, and 1.5 * 1.4 = 2.1.
        assert_eq!(positions[3], [100.0, 5.0, 5.0]);
        assert_eq!(positions[4], [100.0, 5.0, 5.0 + 2.1]);
        assert_eq!(positions[5], [100.0, 5.0 - 2.1, 5.0]);
        let textures: Vec<[f32; 2]> = out.iter().take(3).map(|v| v.texture).collect();
        assert_eq!(textures, [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]);
        assert_eq!(out[0].color, [9.0 / 255.0, 1.0 / 255.0, 0.0, 1.0]);
        assert_eq!(out[5].color, [250.0 / 255.0, 1.0 / 255.0, 0.0, 1.0]);
        // At exactly 20 the scale is already 1 + 0.08.
        let edge = palette().particle_triangles(
            &[SceneParticle {
                origin: Vec3::new(20.0, 0.0, 0.0),
                color: 0,
                ..SceneParticle::default()
            }],
            ParticleTexture::Quake,
            &eye(),
        );
        assert_eq!(edge[1].position, [20.0, 0.0, 1.5 * 1.08]);
        // Quake has no flakes: a flake is the dot at scale 1 over the whole texture.
        let flake = palette().particle_triangles(
            &[SceneParticle {
                origin: Vec3::new(10.0, 0.0, 0.0),
                sprite: ParticleSprite::Flake(69),
                ..SceneParticle::default()
            }],
            ParticleTexture::Quake,
            &eye(),
        );
        assert_eq!(flake[1].position, [10.0, 0.0, 1.5]);
        assert_eq!(flake[1].texture, [1.0, 0.0]);
    }

    // spec H2-19.13: Hexen II's texture is 16 by 16, white, with its `dottexture` as the alpha,
    // read transposed
    #[test]
    fn hexen2s_particle_texture_is_its_dot_transposed() {
        let image = particle_texture(ParticleTexture::Hexen2);
        assert_eq!((image.width, image.height), (16, 16));
        let alpha = |x: usize, y: usize| image.rgba[(y * 16 + x) * 4 + 3];
        assert_eq!(&image.rgba[..4], [255, 255, 255, 0]);
        // dottexture[1][3] = 1 goes to data[3][1]: x 1, y 3; dottexture[3][1] = 1 too, but
        // dottexture[1][12] = 1 and dottexture[12][1] = 1 while dottexture[2][11] = 1 and
        // dottexture[11][2] = 0 show the transposition.
        assert_eq!(alpha(1, 3), 255);
        assert_eq!(alpha(2, 11), 255);
        assert_eq!(alpha(11, 2), 0);
        assert_eq!(alpha(0, 0), 0);
        assert_eq!(alpha(15, 15), 0);
    }

    fn hexen2(particle: SceneParticle, at: f32) -> Vec<super::ParticleVertex> {
        palette().particle_triangles(
            &[SceneParticle {
                origin: Vec3::new(at, 0.0, 0.0),
                ..particle
            }],
            ParticleTexture::Hexen2,
            &eye(),
        )
    }

    // spec H2-19.13: a Hexen II dot takes `ptex_coord[0]` at scale 1, growing by 0.004 a unit
    // from 20
    #[test]
    fn hexen2_dots_take_the_first_corner() {
        let out = hexen2(SceneParticle::default(), 10.0);
        let textures: Vec<[f32; 2]> = out.iter().map(|v| v.texture).collect();
        assert_eq!(textures, [[1.0, 0.0], [1.0, 0.5], [0.5, 0.0]]);
        assert_eq!(out[1].position, [10.0, 0.0, 1.5]);
        assert_eq!(out[2].position, [10.0, -1.5, 0.0]);
        let far = hexen2(SceneParticle::default(), 100.0);
        assert_eq!(far[1].position, [100.0, 0.0, 2.1]);
    }

    // spec H2-19.12: a snowflake's scale is `count / 10`, an int division, and its corners are
    // the fourth from 69, the third from 40, the second from 30, else the first
    #[test]
    fn hexen2_flakes_scale_by_their_count() {
        let flake = |count: u8, at: f32| {
            hexen2(
                SceneParticle {
                    sprite: ParticleSprite::Flake(count),
                    ..SceneParticle::default()
                },
                at,
            )
        };
        let corners = |count: u8| flake(count, 10.0)[1].texture;
        assert_eq!(corners(29), [1.0, 0.5]);
        assert_eq!(corners(30), [0.5, 1.0]);
        assert_eq!(corners(39), [0.5, 1.0]);
        assert_eq!(corners(40), [0.815, 0.0]);
        assert_eq!(corners(68), [0.815, 0.0]);
        assert_eq!(corners(69), [1.0, 0.18]);
        assert_eq!(corners(255), [1.0, 0.18]);
        assert_eq!(flake(29, 10.0)[1].position, [10.0, 0.0, 1.5 * 2.0]);
        assert_eq!(
            flake(9, 10.0)[1].position,
            [10.0, 0.0, 0.0],
            "count 9 is scale 0"
        );
        // From 20 the base is added to: 4 + 100 * 0.004.
        assert_eq!(flake(40, 100.0)[1].position, [100.0, 0.0, 1.5 * 4.4]);
    }

    // spec H2-19.14: colours from 256 are `d_8to24TranslucentTable`'s, the palette colour of
    // `ColorIndex[c / 16]` with the alpha `ColorPercent[15 - c % 16]`; palette colours are
    // opaque
    #[test]
    fn hexen2_translucent_colours() {
        let colour = |color: u8, shade| {
            hexen2(
                SceneParticle {
                    color,
                    shade,
                    ..SceneParticle::default()
                },
                10.0,
            )[0]
            .color
        };
        let rgba = |r: f32, a: f32| [r / 255.0, 1.0 / 255.0, 0.0, a / 255.0];
        assert_eq!(colour(0, ParticleShade::Translucent), rgba(0.0, 247.0));
        assert_eq!(colour(15, ParticleShade::Translucent), rgba(0.0, 25.0));
        assert_eq!(colour(16, ParticleShade::Translucent), rgba(31.0, 247.0));
        assert_eq!(colour(31, ParticleShade::Translucent), rgba(31.0, 25.0));
        assert_eq!(colour(0xc5, ParticleShade::Translucent), rgba(199.0, 191.0));
        assert_eq!(colour(255, ParticleShade::Translucent), rgba(231.0, 25.0));
        assert_eq!(colour(255, ParticleShade::Palette), rgba(255.0, 255.0));
    }
}
