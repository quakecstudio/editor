// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2007-2008 Kristian Duske
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/gl_rlight.c, R_PushDlights, R_MarkLights
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/gl_rsurf.c, BuildSurfaceDisplayList, GL_CreateSurfaceLightmap, R_BuildLightMap
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_rlight.c, R_MarkLights
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/r_brush.c, R_BuildLightMap, R_UploadLightmap, R_AddDynamicLights
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_texmgr.c, TexMgr_LoadPalette
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_model.c, Mod_CheckFullbrights, Mod_LoadTextures
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/gl_model.c, Mod_SetDrawingFlags

//! A BSP's world surfaces as the GPU draws them (REND-1): each face a fan of triangles with its
//! texture and lightmap coordinates, the textures through the palette, and every face's light
//! packed into one lightmap atlas, made again as the light styles change (REND-5).
//!
//! Coloured light from a `.lit` file (REND-6) follows QuakeSpasm's `R_BuildLightMap`, cited in
//! `docs/spec/render.md` for its behaviour, as `qs-bsp` reads the file; none of its code is
//! ported.

use qs_bsp::{
    BSP_LIGHTDATA_BYTES, Bsp, BspVersion, Face, Lit, SURF_DRAWSKY, SURF_DRAWTILED, SURF_DRAWTURB,
    Texinfo,
};
use qs_client::{DynamicLight, LightKind};
use qs_units::{Bounds, Vec3};
use qs_wad::texture::{Palette as WadPalette, PaletteIndex};

use crate::alias::rotate_for_entity;
use crate::look::Look;
use crate::replace::{Replacement, TextureFiles};
use crate::styles::LightStyles;
use crate::surfaces::{Fullbrights, Overbright, Surfaces};
use crate::{CHANNEL_MAX, RGB, RGBA_BYTES};

/// A face with no texinfo's `vecs`.
const NO_VECS: [[f32; 4]; 2] = [[0.0; 4]; 2];
/// `l+0.5`: a light's nearest texel (REND-5.3).
const HALF: f32 = 0.5;
/// GLQuake's `vid_gamma` on any card but a 3Dfx, "default to 0.7 on non-3dfx hardware"
/// (REND-3.1).
pub const GAMMA: f32 = 0.7;

/// The bytes of `gfx/palette.lmp`: 256 colours of three bytes (REND-1.8).
const PALETTE_BYTES: usize = 768;
/// `t >>= 7` in `R_BuildLightMap` (REND-1.13).
const LIGHT_SHIFT: u32 = 7;
/// `blocklights[t*smax + s] += (rad - dist)*256`: a dynamic light's share of a texel is in
/// the same 8.8 units as a style's (REND-7.2).
const DLIGHT_SCALE: f32 = 256.0;
/// uHexen2's share of each channel in its grey lightmap texel (H2-28.2).
const UHEXEN2_GREY: f32 = 0.33;
/// `blocklights[i] = 255*256` for a map with no light data (REND-1.5).
const FULL_BRIGHT_SUM: u32 = 255 * 256;
/// The world units of one lightmap texel, `s*16` (REND-7.2).
const TEXEL_UNITS: f32 = 16.0;
/// `MAX_DLIGHTS`: the lights `R_PushDlights` marks, one bit each (REND-7.1), QuakeSpasm's 64
/// (REND-7.7).
pub(crate) const REND_MAX_DLIGHTS: usize = 64;
/// The world units of one lightmap texel, `light_s*16` (REND-1.3).
const LIGHTMAP_TEXEL: f32 = 16.0;
/// The atlas's width in texels; its height grows with the faces it holds.
const ATLAS_WIDTH: usize = 1024;

/// Why a map's surfaces could not be built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MeshError {
    /// The palette is not 768 bytes (REND-1.8).
    Palette(usize),
    /// The BSP has no world model.
    NoWorld,
    /// The lightmaps do not fit one texture of the largest size a GPU is sure to have.
    AtlasTooLarge,
}

impl core::fmt::Display for MeshError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Palette(size) => write!(f, "a palette is 768 bytes, not {size}"),
            Self::NoWorld => f.write_str("the BSP has no world model"),
            Self::AtlasTooLarge => f.write_str("the lightmaps do not fit one 1024 by 8192 texture"),
        }
    }
}

impl core::error::Error for MeshError {}

/// The 256 colours texture pixels index (REND-1.8), and which of them glow (REND-13.24,
/// H2-22.13).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Palette {
    colours: [[u8; 3]; 256],
    glowing: GlowingColours,
}

/// Which of a palette's colours a texture or skin draws at full brightness, whatever the light.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlowingColours {
    /// Quake's: 224 to 255 (REND-13.24).
    #[default]
    Quake,
    /// Hexen II's: none, its colormap keeping no colour at every light level (H2-22.13).
    None,
}

impl From<qc_progs::Game> for GlowingColours {
    /// The colours `game`'s textures and skins draw at full brightness: Quake's 224 to 255
    /// (REND-13.24), none in Hexen II (H2-22.13).
    fn from(game: qc_progs::Game) -> Self {
        match game {
            qc_progs::Game::Quake | qc_progs::Game::QuakeWorld => Self::Quake,
            qc_progs::Game::Hexen2 => Self::None,
        }
    }
}

impl From<&WadPalette> for Palette {
    /// The same colours as a WAD's texture palette, as `gfx/palette.lmp` holds them.
    fn from(palette: &WadPalette) -> Self {
        let mut colours = [[0; _]; _];
        for (colour, index) in colours.iter_mut().zip(0..=u8::MAX) {
            *colour = palette.colour(PaletteIndex::new(index));
        }
        Self {
            colours,
            glowing: GlowingColours::Quake,
        }
    }
}

impl Palette {
    /// The palette `gfx/palette.lmp` holds: 256 red, green and blue triples.
    ///
    /// # Errors
    ///
    /// [`MeshError::Palette`] when `bytes` is not 768 bytes long.
    pub fn read(bytes: &[u8]) -> Result<Self, MeshError> {
        if bytes.len() != PALETTE_BYTES {
            return Err(MeshError::Palette(bytes.len()));
        }
        Ok(Self::of(bytes))
    }

    /// The palette FTE has for a game with none: `default_quakepal` of `client/renderer.c`
    /// (FTEMAT-7.9).
    #[must_use]
    pub fn built_in() -> Self {
        Self::of(include_bytes!("../assets/palette.lmp"))
    }

    fn of(bytes: &[u8]) -> Self {
        let mut colours = [[0_u8; 3]; 256];
        let (triples, _) = bytes.as_chunks::<3>();
        for (colour, rgb) in colours.iter_mut().zip(triples) {
            *colour = *rgb;
        }
        Self {
            colours,
            glowing: GlowingColours::Quake,
        }
    }

    /// The palette with `glowing` the colours that glow (H2-22.13).
    #[must_use]
    pub const fn with_glowing(mut self, glowing: GlowingColours) -> Self {
        self.glowing = glowing;
        self
    }

    /// The palette with each byte corrected by `gamma` as `Check_Gamma` corrects it (REND-3.1):
    /// `pow ((c+1)/256.0, gamma)*255 + 0.5`, kept within 0 to 255. [`GAMMA`] is GLQuake's on
    /// any card but a 3Dfx.
    #[must_use]
    pub fn with_gamma(&self, gamma: f32) -> Self {
        let correct = |c: u8| {
            let f = ((f32::from(c) + 1.0) / 256.0).powf(gamma);
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "spec REND-3.1: C's (unsigned char) of a value kept within 0 to 255"
            )]
            let byte = (f * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            byte
        };
        Self {
            colours: self.colours.map(|rgb| rgb.map(correct)),
            glowing: self.glowing,
        }
    }

    /// The colour of index `index`, opaque.
    pub(crate) fn rgba(&self, index: u8) -> [u8; 4] {
        let [r, g, b] = self
            .colours
            .get(usize::from(index))
            .copied()
            .unwrap_or_default();
        [r, g, b, 255]
    }

    /// `Mod_FloodFillSkin`'s `filledcolor` (REND-4.1): the first index whose `d_8to24table`
    /// entry is `255 << 0`, red 255 with alpha 0, which only index 255, the one transparent
    /// entry, can be, and only when its colour is pure red; else 0.
    pub(crate) fn filled_colour(&self) -> u8 {
        if self.colours.last() == Some(&[255, 0, 0]) {
            255
        } else {
            0
        }
    }

    /// A texture's first mip level, its 8-bit `pixels` `width` by `height`, through this
    /// palette (REND-1.8).
    fn image(&self, pixels: &[u8], (width, height): (u32, u32)) -> Image {
        Image {
            width: width.max(1),
            height: height.max(1),
            rgba: if pixels.is_empty() {
                vec![0, 0, 0, 255]
            } else {
                pixels.iter().flat_map(|&p| self.rgba(p)).collect()
            },
        }
    }

    /// REND-13.24: the 8-bit `pixels` of a `width` by `height` image split as QuakeSpasm loads a
    /// texture or skin with fullbrights, through `TexMgr_LoadPalette`'s two palettes: its own
    /// texels with "224-255 ... black" (`d_8to24table_nobright`), and its glow with "0-223 ...
    /// black" (`d_8to24table_fbright`); `None` when no texel is 224 or above
    /// (`Mod_CheckFullbrights`); `None` too for a palette with no fullbrights, Hexen II's
    /// (H2-22.13).
    pub(crate) fn fullbright_split(
        &self,
        pixels: &[u8],
        (width, height): (u32, u32),
    ) -> Option<[Image; 2]> {
        match self.glowing {
            GlowingColours::Quake => {}
            GlowingColours::None => return None,
        }
        if !pixels.iter().any(|&p| p >= FULLBRIGHT_FIRST) {
            return None;
        }
        let black = [0, 0, 0, CHANNEL_MAX];
        let mut lit = Vec::with_capacity(pixels.len().saturating_mul(RGBA_BYTES));
        let mut glow = Vec::with_capacity(pixels.len().saturating_mul(RGBA_BYTES));
        for &p in pixels {
            if p >= FULLBRIGHT_FIRST {
                lit.extend(black);
                glow.extend(self.rgba(p));
            } else {
                lit.extend(self.rgba(p));
                glow.extend(black);
            }
        }
        let layer = |rgba| Image {
            width: width.max(1),
            height: height.max(1),
            rgba,
        };
        Some([layer(lit), layer(glow)])
    }

    /// REND-2.3: the sky's solid layer, its texture's right half, and its alpha layer, the left
    /// half with colour 0 transparent and coloured as the solid layer's average, so filtering
    /// draws no dark fringe at a cloud's edge (`R_InitSky`); `None` when it is not 256 by 128.
    fn sky_layers(&self, texture: &qs_bsp::Texture<'_>) -> Option<[Image; 2]> {
        let pixels = texture.mip(0)?;
        if (texture.width, texture.height) != (256, 128) {
            return None;
        }
        let row = |i: usize| {
            pixels
                .get(i.checked_mul(2 * SKY_LAYER)?..)
                .map(|r| r.iter().take(2 * SKY_LAYER))
        };
        let mut solid = Vec::with_capacity(SKY_LAYER * SKY_LAYER * 4);
        let mut sums = [0_u32; RGB];
        for i in 0..SKY_LAYER {
            for &p in row(i)?.skip(SKY_LAYER) {
                let rgba = self.rgba(p);
                for (sum, &c) in sums.iter_mut().zip(&rgba) {
                    *sum = sum.saturating_add(u32::from(c));
                }
                solid.extend(rgba);
            }
        }
        let count = u32::try_from(SKY_LAYER * SKY_LAYER).ok()?;
        let [r, g, b] =
            sums.map(|s| u8::try_from(s.checked_div(count).unwrap_or(0)).unwrap_or(u8::MAX));
        let mut alpha = Vec::with_capacity(SKY_LAYER * SKY_LAYER * 4);
        for i in 0..SKY_LAYER {
            for &p in row(i)?.take(SKY_LAYER) {
                if p == 0 {
                    alpha.extend([r, g, b, 0]);
                } else {
                    alpha.extend(self.rgba(p));
                }
            }
        }
        let side = u32::try_from(SKY_LAYER).ok()?;
        let layer = |rgba| Image {
            width: side,
            height: side,
            rgba,
        };
        Some([layer(solid), layer(alpha)])
    }

    /// `texture`, drawn as `surface` in `look`, through this palette, and its fullbright split
    /// when it has one: REND-13.24 splits a regular texture, not the sky or a liquid, and REND-13.22 one
    /// with a palette of its own only when its name says it glows; REND-13.26: QuakeSpasm
    /// loads a `{` texture with `TEXPREF_ALPHA`, its splits with the fence palettes.
    fn layers(
        &self,
        texture: &qs_bsp::Texture<'_>,
        surface: Option<Surface>,
        (look, files): (Look, Option<TextureFiles<'_>>),
    ) -> (Image, Option<[Image; 2]>) {
        // REND-13.28: an image on the search path replaces the texture in QuakeSpasm's look;
        // H2-28.2: uHexen2's loads none.
        let found = match look {
            Look::QuakeSpasm => files.and_then(|files| files.replacement(texture)),
            Look::GlQuake | Look::Hexen2 => None,
        };
        match found {
            Some(Replacement::Warp(image)) => return (image, None),
            Some(Replacement::Regular { image, glow }) => {
                let split = glow.map(|glow| [image.clone(), glow]);
                return (image, split);
            }
            None => {}
        }
        let pixels = look.texture_pixels(texture);
        let size = (texture.width, texture.height);
        let mut image = self.image(&pixels, size);
        let mut split = (surface == Some(Surface::Lit)
            && (texture.palette.is_none() || valve_fullbright_name(&texture.name)))
        .then(|| self.fullbright_split(&pixels, size))
        .flatten();
        let fence = match look {
            Look::QuakeSpasm => texture.name.first() == Some(&FENCE_MARK),
            Look::GlQuake | Look::Hexen2 => false,
        };
        if fence {
            image.fence(&pixels, FenceColour::Palette);
            for layer in split.iter_mut().flatten() {
                layer.fence(&pixels, FenceColour::Black);
            }
        }
        (image, split)
    }

    /// The sky `texture`'s two layers in a BSP of `version` drawn in `look`: REND-2.8's for a
    /// Quake 64 BSP, as `Mod_LoadTextures` loads its sky with `Sky_LoadTextureQ64`; else
    /// GLQuake's `R_InitSky` cut (REND-2.3) or QuakeSpasm's `Sky_LoadTexture` (REND-13.25).
    fn sky_of(
        &self,
        texture: &qs_bsp::Texture<'_>,
        version: BspVersion,
        look: Look,
    ) -> Option<[Image; 2]> {
        match (version, look) {
            (BspVersion::Quake64, _) => self.quake64_sky_layers(texture),
            (
                BspVersion::Bsp29 | BspVersion::Bsp2Psb | BspVersion::Bsp2 | BspVersion::Valve,
                // H2-28.2: uHexen2's `R_InitSky` is GLQuake's.
                Look::GlQuake | Look::Hexen2,
            ) => self.sky_layers(texture),
            (
                BspVersion::Bsp29 | BspVersion::Bsp2Psb | BspVersion::Bsp2 | BspVersion::Valve,
                Look::QuakeSpasm,
            ) => self.quakespasm_sky_layers(texture),
        }
    }

    /// REND-13.25: a sky's layers as QuakeSpasm's `Sky_LoadTexture` cuts them, of any size
    /// at least 2 wide and 1 high: the solid layer the right half, and the alpha layer the left
    /// half with colour 0 made 255, which `d_8to24table` makes transparent, each transparent
    /// texel then coloured by `TexMgr_AlphaEdgeFix`; a left half with no 255 is opaque, as
    /// `TexMgr_LoadImage8` drops `TEXPREF_ALPHA` from it.
    fn quakespasm_sky_layers(&self, texture: &qs_bsp::Texture<'_>) -> Option<[Image; 2]> {
        if (texture.width, texture.height) != SKY_SIZE {
            tracing::warn!(
                "Sky texture {} is {} x {}, expected 256 x 128",
                String::from_utf8_lossy(&texture.name),
                texture.width,
                texture.height
            );
        }
        if texture.width < 2 || texture.height < 1 {
            return None;
        }
        let pixels = texture.mip(0)?;
        let width = usize::try_from(texture.width).ok()?;
        let half = width.checked_div(2)?;
        let mut solid = Vec::new();
        let mut front = Vec::new();
        for row in pixels.chunks_exact(width) {
            let (left, right) = (row.get(..half)?, row.get(half..half.checked_mul(2)?)?);
            solid.extend(right.iter().flat_map(|&p| self.rgba(p)));
            front.extend(left.iter().map(|&p| if p == 0 { TRANSPARENT } else { p }));
        }
        let masked = front.contains(&TRANSPARENT);
        let alpha = front
            .iter()
            .flat_map(|&p| {
                let [r, g, b, a] = self.rgba(p);
                match (masked, p) {
                    (true, TRANSPARENT) => [r, g, b, 0],
                    _ => [r, g, b, a],
                }
            })
            .collect();
        let layer = |rgba| Image {
            width: u32::try_from(half).unwrap_or(0),
            height: texture.height,
            rgba,
        };
        let mut alpha = layer(alpha);
        if masked {
            alpha.alpha_edge_fix();
        }
        Some([layer(solid), alpha])
    }

    /// REND-2.8: a Quake 64 sky's layers as QuakeSpasm's `Sky_LoadTextureQ64` cuts them: the
    /// solid layer its texture's lower half, and the alpha layer its upper half with every
    /// texel's alpha `128`; `None` when it is narrower than 1 or shorter than 2.
    fn quake64_sky_layers(&self, texture: &qs_bsp::Texture<'_>) -> Option<[Image; 2]> {
        if (texture.width, texture.height) != QUAKE64_SKY_SIZE {
            tracing::debug!(
                "Q64 sky texture {} is {} x {}, expected 32 x 64",
                String::from_utf8_lossy(&texture.name),
                texture.width,
                texture.height
            );
        }
        if texture.width < 1 || texture.height < 2 {
            return None;
        }
        let half = texture.height.checked_div(2)?;
        let count = usize::try_from(texture.width.checked_mul(half)?).ok()?;
        let pixels = texture.mip(0)?;
        let front = pixels.get(..count)?;
        let back = pixels.get(count..count.checked_mul(2)?)?;
        let layer = |rgba| Image {
            width: texture.width,
            height: half,
            rgba,
        };
        let solid = back.iter().flat_map(|&p| self.rgba(p)).collect();
        let alpha = front
            .iter()
            .flat_map(|&p| {
                let [r, g, b, _] = self.rgba(p);
                [r, g, b, QUAKE64_SKY_ALPHA]
            })
            .collect();
        Some([layer(solid), layer(alpha)])
    }
}

/// An RGBA image, rows top to bottom.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Image {
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// Four bytes a pixel.
    pub rgba: Vec<u8>,
}

impl Image {
    /// REND-13.26: a fence texture of 8-bit `pixels` as `TexMgr_LoadImage8` loads it with
    /// `TEXPREF_ALPHA`: when a texel is 255, each such texel transparent, coloured as `colour`
    /// says, and then [`Image::alpha_edge_fix`]; with none, as it is ("`detect false alpha
    /// cases`").
    fn fence(&mut self, pixels: &[u8], colour: FenceColour) {
        if !pixels.contains(&TRANSPARENT) {
            return;
        }
        for (texel, &p) in self
            .rgba
            .as_chunks_mut::<RGBA_BYTES>()
            .0
            .iter_mut()
            .zip(pixels)
        {
            if p == TRANSPARENT {
                let [r, g, b, _] = *texel;
                *texel = match colour {
                    FenceColour::Palette => [r, g, b, 0],
                    FenceColour::Black => [0; RGBA_BYTES],
                };
            }
        }
        self.alpha_edge_fix();
    }

    /// QuakeSpasm's `TexMgr_AlphaEdgeFix` (REND-13.25): each transparent texel takes the
    /// average of its eight neighbours that are not, each sum divided as an integer, the
    /// neighbours wrapping around the edges; one with none keeps its colour.
    fn alpha_edge_fix(&mut self) {
        let (Ok(width), Ok(height)) = (usize::try_from(self.width), usize::try_from(self.height))
        else {
            return;
        };
        let before = self.rgba.clone();
        let texel = |x: usize, y: usize| -> Option<[u8; RGBA_BYTES]> {
            let at = y
                .checked_mul(width)?
                .checked_add(x)?
                .checked_mul(RGBA_BYTES)?;
            before.get(at..at.checked_add(RGBA_BYTES)?)?.try_into().ok()
        };
        let around = |n: usize, side: usize| {
            [
                n.checked_sub(1).unwrap_or_else(|| side.saturating_sub(1)),
                n,
                n.checked_add(1).filter(|&next| next < side).unwrap_or(0),
            ]
        };
        for y in 0..height {
            for x in 0..width {
                if texel(x, y).is_none_or(|[_, _, _, a]| a != 0) {
                    continue;
                }
                let mut sums = [0_u32; RGB];
                let mut count = 0_u32;
                for ny in around(y, height) {
                    for nx in around(x, width) {
                        if (nx, ny) == (x, y) {
                            continue;
                        }
                        let Some([r, g, b, a]) = texel(nx, ny) else {
                            continue;
                        };
                        if a != 0 {
                            for (sum, c) in sums.iter_mut().zip([r, g, b]) {
                                *sum = sum.saturating_add(u32::from(c));
                            }
                            count = count.saturating_add(1);
                        }
                    }
                }
                let Some(at) = y.checked_mul(width).and_then(|r| r.checked_add(x)) else {
                    continue;
                };
                let at = at.saturating_mul(RGBA_BYTES);
                if let Some(rgb) = self.rgba.get_mut(at..at.saturating_add(RGB)) {
                    for (c, sum) in rgb.iter_mut().zip(sums) {
                        if let Some(mean) = sum.checked_div(count) {
                            *c = u8::try_from(mean).unwrap_or(u8::MAX);
                        }
                    }
                }
            }
        }
    }

    /// A square image `side` pixels a side of `rgba`; one transparent texel for a side too wide
    /// for the texture's size, which never comes from the fixed sizes it is made with.
    pub(crate) fn square(side: usize, rgba: Vec<u8>) -> Self {
        match u32::try_from(side) {
            Ok(side) => Self {
                width: side,
                height: side,
                rgba,
            },
            Err(_) => Self {
                width: 1,
                height: 1,
                rgba: vec![0; RGBA_BYTES],
            },
        }
    }
}

/// What a fence texture's transparent texel is coloured before `TexMgr_AlphaEdgeFix`
/// (REND-13.26).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FenceColour {
    /// `d_8to24table`'s, palette 255's colour with alpha 0: the whole texture's.
    Palette,
    /// The fence palettes' "`d_8to24table_nobright_fence[255] = 0;`" and
    /// "`d_8to24table_fbright_fence[255] = 0;`": a fullbright split's.
    Black,
}

/// A rectangle of the lightmap atlas a relight made again, and where it sits (REND-5.7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LightmapPatch {
    /// The atlas texel of its top left corner.
    pub at: [u32; 2],
    /// Its texels.
    pub image: Image,
}

/// One corner of a surface's triangles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    /// Its position in the map.
    pub position: [f32; 3],
    /// Its texture coordinates (REND-1.2).
    pub texture: [f32; 2],
    /// Its lightmap atlas coordinates (REND-1.3).
    pub light: [f32; 2],
}

/// Whether a liquid face with a lightmap is drawn lit, QuakeSpasm's and Ironwail's
/// `r_litwater` (REND-2.7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LitWater {
    /// `r_litwater 1`, the default: in a map whose world has lit water, each liquid face with
    /// a lightmap is darkened by it as a lit face is; for a world, that it has lit water.
    #[default]
    Lit,
    /// `r_litwater 0`: every liquid drawn at its texture's colour, as GLQuake draws it
    /// (REND-1.6).
    Unlit,
}

/// The light coordinates a face with none to draw is given, which the turbulent shader reads
/// as full bright (REND-2.7).
pub(crate) const NO_LIGHTMAP: [f32; 2] = [-1.0, -1.0];

/// How a surface is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// Its texture darkened by its lightmap (REND-1).
    Lit,
    /// Turbulent: water, slime, lava and teleporters, rippling (REND-2.2), blended or not.
    Turbulent(Liquid),
    /// The sky's two scrolling layers (REND-2.3).
    Sky,
}

impl Surface {
    /// Whether it is drawn the way `other` is, a liquid's blend aside.
    #[must_use]
    pub const fn drawn_as(self, other: Self) -> bool {
        match (self, other) {
            (Self::Lit, Self::Lit)
            | (Self::Sky, Self::Sky)
            | (Self::Turbulent(_), Self::Turbulent(_)) => true,
            (Self::Lit | Self::Turbulent(_) | Self::Sky, _) => false,
        }
    }
}

/// How a liquid is drawn over the scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Liquid {
    /// Blended at `r_wateralpha` (REND-9.1).
    Blended,
    /// At its full alpha whatever `r_wateralpha` is: Hexen II's but two (H2-22.14).
    Opaque,
}

/// Which liquids a game blends at `r_wateralpha`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Liquids {
    /// Quake's: every one (REND-9.1).
    #[default]
    Quake,
    /// Hexen II's: only `*rtex078` and `*lowlight`, uHexen2's `SURF_TRANSLUCENT` (H2-22.14).
    Hexen2,
}

/// The names, from their start and in any case, of the textures uHexen2's `Mod_SetDrawingFlags`
/// marks `SURF_TRANSLUCENT`: "`!q_strncasecmp(out->texinfo->texture->name,"*rtex078",8) ||
/// !q_strncasecmp(out->texinfo->texture->name,"*lowlight",9)`" (H2-22.14).
const HEXEN2_BLENDED_LIQUIDS: [&[u8]; 2] = [b"*rtex078", b"*lowlight"];

impl From<qc_progs::Game> for Liquids {
    /// The liquids `game` blends at `r_wateralpha`: Quake's every one (REND-9.1), Hexen II's
    /// two (H2-22.14).
    fn from(game: qc_progs::Game) -> Self {
        match game {
            qc_progs::Game::Quake | qc_progs::Game::QuakeWorld => Self::Quake,
            qc_progs::Game::Hexen2 => Self::Hexen2,
        }
    }
}

impl Liquids {
    /// How a liquid of the texture `name` is drawn.
    #[must_use]
    pub fn liquid(self, name: &[u8]) -> Liquid {
        match self {
            Self::Quake => Liquid::Blended,
            Self::Hexen2 => {
                let blended = HEXEN2_BLENDED_LIQUIDS.iter().any(|prefix| {
                    name.get(..prefix.len())
                        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
                });
                if blended {
                    Liquid::Blended
                } else {
                    Liquid::Opaque
                }
            }
        }
    }
}

/// A texture's frames (REND-2.1): `anim_total`, `anim_min`, `anim_max` and the next frame's
/// texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Animation {
    /// The frames in the cycle.
    pub total: u32,
    /// The first frame this texture is.
    pub min: u32,
    /// The frame after the last this texture is.
    pub max: u32,
    /// The next frame's texture.
    pub next: TextureIndex,
}

/// A texture's place in [`MapMesh::textures`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextureIndex(usize);

impl TextureIndex {
    /// The texture at `index`.
    #[must_use]
    pub const fn new(index: usize) -> Self {
        Self(index)
    }

    /// Its place in the textures.
    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }
}

/// A model's place in [`MapMesh::models`]: the world is the first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModelIndex(usize);

impl ModelIndex {
    /// The world, the first model.
    pub const WORLD: Self = Self(0);

    /// The model at `index`.
    #[must_use]
    pub const fn new(index: usize) -> Self {
        Self(index)
    }

    /// Its place in the models.
    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }
}

/// The triangles drawn with one texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Batch {
    /// The texture.
    pub texture: TextureIndex,
    /// How it is drawn.
    pub surface: Surface,
    /// The first index into [`MapMesh::indices`].
    pub first: u32,
    /// How many indices it draws.
    pub count: u32,
    /// The model it draws.
    pub model: ModelIndex,
}

/// A BSP's world model ready for the GPU (REND-1).
#[derive(Clone, Debug, PartialEq)]
pub struct MapMesh {
    /// Every vertex.
    pub vertices: Vec<Vertex>,
    /// Three indices a triangle.
    pub indices: Vec<u32>,
    /// The triangles of each texture, in texture order.
    pub batches: Vec<Batch>,
    /// The BSP's textures through the palette, a missing one as a 1 by 1 black image.
    pub textures: Vec<Image>,
    /// Each regular texture with fullbright texels split in two, its texels with them black
    /// and its glow of them alone, drawn instead of the texture when they glow (REND-13.24,
    /// REND-13.15).
    pub splits: Vec<Option<[Image; 2]>>,
    /// For each sky texture, its two layers, the solid one and the alpha one (REND-2.3).
    pub skies: Vec<Option<[Image; 2]>>,
    /// Each texture's frames, `None` for one that does not animate (REND-2.1).
    pub animations: Vec<Option<Animation>>,
    /// Every face's light for the styles last applied (REND-1.13, REND-5, REND-6).
    pub lightmap: Image,
    /// What [`MapMesh::lightmap`] is made from, to make it again as the styles change.
    pub lightmaps: Lightmaps,
    /// The world model's bounds.
    pub bounds: Bounds,
    /// Each model's placement when the mesh was built, the world first; a model's vertices
    /// are its own, drawn moved by its placement's matrix (REND-1.9).
    pub models: Vec<Placement>,
    /// The look it was built in, which the renderer draws it in (REND-13).
    pub look: Look,
    /// How its surfaces are textured and lit, the look's until set (REND-13.15 to
    /// REND-13.17).
    pub surfaces: Surfaces,
    /// The world's light data, QuakeSpasm's `lightdata` ([`Bsp::light_data`]), which its
    /// light point reads (REND-13.20).
    pub lightdata: Vec<u8>,
}

impl MapMesh {
    /// The world model of `bsp`, its textures read through `palette`, in `look` (REND-1,
    /// REND-13).
    ///
    /// # Errors
    ///
    /// [`MeshError::NoWorld`] when the BSP has no model, and [`MeshError::AtlasTooLarge`] when
    /// the lightmaps do not fit one texture.
    pub fn build(bsp: &Bsp<'_>, palette: &Palette, look: Look) -> Result<Self, MeshError> {
        let mut builder = MeshBuilder::new(palette, look);
        builder.add(bsp, &[Placement::WORLD])?;
        Ok(builder.finish())
    }

    /// Makes [`MapMesh::lightmap`] again for `styles` where a style some face reads changed
    /// since it was made; the rectangles of the atlas made again, none when nothing changed
    /// (REND-5.5, REND-5.7).
    pub fn relight(&mut self, styles: &LightStyles) -> Vec<LightmapPatch> {
        self.relight_with(styles, &[])
    }

    /// [`MapMesh::relight`] with the frame's dynamic lights added to the faces they reach
    /// (REND-7.1, REND-7.2): a face is made again when a style it reads changed, when a light
    /// marks it this frame, or when one did last frame and must be taken off.
    pub(crate) fn relight_with(
        &mut self,
        styles: &LightStyles,
        lights: &[DynamicLight],
    ) -> Vec<LightmapPatch> {
        let marks = self.lightmaps.mark_lights(lights);
        // Nothing to make again: no style a face reads changed, no light marks a face now and
        // none did last frame, so every face below would be skipped.
        if marks.is_empty() && self.lightmaps.marks.is_empty() && *styles == self.lightmaps.applied
        {
            return Vec::new();
        }
        let mut changes = Changes::default();
        // Only the faces whose light changed are made again, as `R_RenderDynamicLightmaps`
        // rebuilds only a stale or lit face.
        for (index, face) in self.lightmaps.faces.iter().enumerate() {
            let bits = marks.get(index).copied().unwrap_or(0);
            let before = self.lightmaps.marks.get(index).copied().unwrap_or(0);
            if bits == 0 && before == 0 && !face.stale(styles, &self.lightmaps.applied) {
                continue;
            }
            let texels = face.texels(styles, lights, bits, self.lightmaps.light());
            face.blit(&texels, &mut self.lightmap.rgba);
            changes.add(face.at, face.size);
        }
        styles.clone_into(&mut self.lightmaps.applied);
        self.lightmaps.marks = marks;
        changes.patches(&self.lightmap)
    }

    /// Textures and lights the surfaces as `surfaces` say (REND-13.15): a change to
    /// `gl_overbright` makes the whole lightmap again for the styles last applied, as
    /// `R_RebuildAllLightmaps` does, the dynamic lights left for the next frame to mark.
    pub fn set_surfaces(&mut self, surfaces: Surfaces) {
        if surfaces.overbright != self.surfaces.overbright {
            self.lightmaps.overbright = surfaces.overbright;
            self.lightmaps.marks.clear();
            self.lightmap = self.lightmaps.image(&self.lightmaps.applied.clone());
        }
        self.surfaces = surfaces;
    }

    /// Texture `slot`'s images as `surfaces` draw it: its split when its fullbrights glow and
    /// it has one, else the texture whole and no glow (REND-13.24, REND-13.15).
    #[must_use]
    pub fn texture(&self, slot: TextureIndex) -> Option<(&Image, Option<&Image>)> {
        let split = match self.surfaces.fullbrights {
            Fullbrights::Glow => self.splits.get(slot.get()).and_then(Option::as_ref),
            Fullbrights::Lit => None,
        };
        match split {
            Some([lit, glow]) => Some((lit, Some(glow))),
            None => self.textures.get(slot.get()).map(|texture| (texture, None)),
        }
    }
}

/// One model of a BSP, drawn at its entity's origin and angles (REND-1.9): the world is model 0
/// unmoved, a door or lift a submodel `*n` of the map, a health box model 0 of its own BSP.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// The model's number in its BSP.
    pub model: usize,
    /// Where it is moved to; its texture coordinates stay its own, so its textures move
    /// with it.
    pub origin: Vec3,
    /// How it is turned: pitch, yaw and roll in degrees.
    pub angles: [f32; 3],
}

impl Placement {
    /// The world: model 0, not moved.
    pub const WORLD: Self = Self {
        model: 0,
        origin: Vec3::ZERO,
        angles: [0.0; 3],
    };

    /// The column-major matrix that moves a model's vertex to where [`Self::position`] puts it.
    #[must_use]
    pub fn matrix(&self) -> [[f32; 4]; 4] {
        let o = self.position(Vec3::ZERO);
        let column = |axis: Vec3| {
            let [x, y, z] = (self.position(axis) - o).get();
            [x, y, z, 0.0]
        };
        let [ox, oy, oz] = o.get();
        [
            column(Vec3::new(1.0, 0.0, 0.0)),
            column(Vec3::new(0.0, 1.0, 0.0)),
            column(Vec3::new(0.0, 0.0, 1.0)),
            [ox, oy, oz, 1.0],
        ]
    }

    /// Where `corner` of the model is drawn: turned by roll about x, then pitch about y, then
    /// yaw about z, then moved to the origin, as `R_RotateForEntity` turns it with the pitch
    /// `R_DrawBrushModel` negates twice (REND-1.9).
    #[must_use]
    pub fn position(&self, corner: Vec3) -> Vec3 {
        // The pitch, negated twice, turns about y as it is.
        rotate_for_entity(self.origin, self.angles, corner)
    }
}

/// What a BSP's own lumps do not say about drawing it: its map's `.lit` file and the images
/// that replace its textures.
#[derive(Clone, Copy, Debug, Default)]
pub struct Extras<'a> {
    /// The map's `.lit` file, which lights its faces in colour (REND-6.3).
    pub lit: Option<&'a Lit<'a>>,
    /// Where QuakeSpasm's look finds the images that replace its textures (REND-13.28).
    pub files: Option<TextureFiles<'a>>,
}

/// Builds one [`MapMesh`] from models of one or more BSPs, all their faces' light packed into
/// one atlas.
pub struct MeshBuilder<'p> {
    palette: &'p Palette,
    atlas: Lightmaps,
    textures: Vec<Image>,
    splits: Vec<Option<[Image; 2]>>,
    look: Look,
    skies: Vec<Option<[Image; 2]>>,
    animations: Vec<Option<Animation>>,
    surfaces: Vec<Surface>,
    by_texture: Vec<Vec<Polygon>>,
    bounds: Option<Bounds>,
    models: Vec<Placement>,
    /// Whether the world, the first BSP added, has lit water, `haslitwater` (REND-2.7).
    world_water: Option<LitWater>,
    /// The world's light data (REND-13.20).
    world_light: Option<Vec<u8>>,
    /// Which liquids are blended (REND-9.1, H2-22.14).
    liquids: Liquids,
}

impl<'p> MeshBuilder<'p> {
    /// An empty mesh whose textures are read through `palette`, lit and coloured as `look`
    /// lights and colours them (REND-13).
    #[must_use]
    pub fn new(palette: &'p Palette, look: Look) -> Self {
        Self {
            palette,
            atlas: Lightmaps::new(look),
            look,
            splits: Vec::new(),
            textures: Vec::new(),
            skies: Vec::new(),
            animations: Vec::new(),
            surfaces: Vec::new(),
            by_texture: Vec::new(),
            bounds: None,
            models: Vec::new(),
            world_water: None,
            world_light: None,
            liquids: Liquids::Quake,
        }
    }

    /// The builder with `liquids`' liquids blended (H2-22.14).
    #[must_use]
    pub const fn with_liquids(mut self, liquids: Liquids) -> Self {
        self.liquids = liquids;
        self
    }

    /// Adds `bsp`'s textures and each of `placements`' models of it (REND-1, REND-2). The
    /// first model added gives the mesh its bounds.
    ///
    /// # Errors
    ///
    /// [`MeshError::NoWorld`] when a placement names a model the BSP does not have, and
    /// [`MeshError::AtlasTooLarge`] when the lightmaps do not fit one texture.
    pub fn add(&mut self, bsp: &Bsp<'_>, placements: &[Placement]) -> Result<(), MeshError> {
        self.add_with(bsp, Extras::default(), placements)
    }

    /// [`MeshBuilder::add`] with what the BSP's own lumps do not say: the map's `.lit` file
    /// (`extras`).
    ///
    /// # Errors
    ///
    /// As [`MeshBuilder::add`].
    pub fn add_with(
        &mut self,
        bsp: &Bsp<'_>,
        extras: Extras<'_>,
        placements: &[Placement],
    ) -> Result<(), MeshError> {
        let light = LightData::of(bsp, extras.lit);
        let base = self.textures.len();
        // REND-2.7: `Mod_LoadFaces` sets `haslitwater` for a liquid face that is not drawn
        // tiled and has samples; the world's decides for every model.
        if self.world_water.is_none() {
            let has = bsp.faces.iter().any(|face| {
                face.flags & SURF_DRAWTURB != 0
                    && face.flags & SURF_DRAWTILED == 0
                    && bsp.version.lofs(face.lightofs) != -1
            });
            self.world_water = Some(if has { LitWater::Lit } else { LitWater::Unlit });
            self.world_light = Some(light.rgb.clone());
        }
        // REND-1.14: the stand-in for a missing texture takes the slot after the BSP's own.
        let notexture = bsp.textures.len();
        let mut surfaces = vec![Surface::Lit; notexture.saturating_add(1)];
        let mut by_texture: Vec<Vec<Polygon>> = vec![Vec::new(); notexture.saturating_add(1)];
        // A surface has one lightmap, shared by every entity drawing its model.
        let mut placed = vec![None; bsp.faces.len()];
        // Each face's slot in the atlas, for the lights to mark (REND-7.1).
        let mut slots = vec![None; bsp.faces.len()];
        let mut roots = Vec::new();
        for placement in placements {
            let model = bsp.models.get(placement.model).ok_or(MeshError::NoWorld)?;
            // REND-7.1 and REND-7.5: the lights walk the world's nodes and a brush model's
            // own, but not an instanced model's (`firstmodelsurface` of 0).
            if self.bounds.is_none() || model.firstface != 0 {
                roots.push(model.headnode.first().copied().unwrap_or(0));
            }
            // The first model added is the world, drawn before every entity (REND-1.11).
            if self.bounds.is_none() {
                self.bounds = Some(Bounds::new(Vec3::from(model.mins), Vec3::from(model.maxs)));
            }
            let index = self.models.len();
            self.models.push(*placement);
            let numbers = model.firstface..model.firstface.saturating_add(model.numfaces);
            for (number, face) in numbers
                .clone()
                .zip(bsp.faces.get(numbers).unwrap_or_default())
            {
                let Some(texinfo) = bsp.texinfo.get(face.texinfo) else {
                    continue;
                };
                let found = texinfo
                    .texture
                    .and_then(|slot| Some((slot, bsp.textures.get(slot)?.as_ref()?)));
                let (slot, size) = match found {
                    Some((slot, texture)) => {
                        (slot, [f32_of(texture.width), f32_of(texture.height)])
                    }
                    None => (notexture, [f32_of(NOTEXTURE_SIDE); 2]),
                };
                let shift = found.map_or(0, |(_, texture)| texture.shift);
                let surface = if found.is_none() {
                    Surface::Lit
                } else if face.flags & SURF_DRAWSKY != 0 {
                    Surface::Sky
                } else if face.flags & SURF_DRAWTURB != 0 {
                    let name = found.map_or(&[][..], |(_, texture)| texture.name.as_slice());
                    Surface::Turbulent(self.liquids.liquid(name))
                } else {
                    Surface::Lit
                };
                // REND-1.6 and REND-1.14: a sky, a liquid and a face with no texture have no
                // lightmap; REND-2.7: but a liquid not drawn tiled has, as
                // `GL_CreateSurfaceLightmap` skips only `SURF_DRAWTILED`.
                let lightmapped = match surface {
                    Surface::Lit => found.is_some(),
                    Surface::Turbulent(_) => face.flags & SURF_DRAWTILED == 0,
                    Surface::Sky => false,
                };
                let place = match placed.get(number).copied().flatten() {
                    Some(place) => Some(place),
                    None if lightmapped => {
                        let place = self.atlas.place(face, bsp, &light)?;
                        if let Some(slot) = slots.get_mut(number) {
                            *slot = Some(self.atlas.faces.len().saturating_sub(1));
                        }
                        if let Some(slot) = placed.get_mut(number) {
                            *slot = Some(place);
                        }
                        Some(place)
                    }
                    None => None,
                };
                if let Some(kind) = surfaces.get_mut(slot) {
                    *kind = surface;
                }
                if let Some(list) = by_texture.get_mut(slot) {
                    list.push(Polygon {
                        corners: corners(face, bsp),
                        model: ModelIndex::new(index),
                        texinfo: *texinfo,
                        size,
                        texturemins: face.texturemins,
                        place,
                        surface,
                        shift,
                    });
                }
            }
        }
        self.atlas.trees.push(Tree::new(bsp, &slots, roots));
        // REND-13.22: a texture with a palette of its own, a Half-Life BSP's or a WAD3's, is
        // read through it, `TexMgr_LoadImage8Valve`; the others through the mesh's (MAP-24).
        let own: Vec<Option<Palette>> = bsp
            .textures
            .iter()
            .map(|texture| {
                let bytes = texture.as_ref()?.palette?;
                Some(Palette::from(&WadPalette::from_wad3(bytes)))
            })
            .collect();
        let palette_of = |slot: usize| {
            own.get(slot)
                .and_then(Option::as_ref)
                .unwrap_or(self.palette)
        };
        for (slot, texture) in bsp.textures.iter().enumerate() {
            let Some(texture) = texture.as_ref() else {
                self.textures.push(black());
                self.splits.push(None);
                continue;
            };
            let (image, split) = palette_of(slot).layers(
                texture,
                surfaces.get(slot).copied(),
                (self.look, extras.files),
            );
            self.textures.push(image);
            self.splits.push(split);
        }
        self.textures.push(notexture_image());
        self.splits.push(None);
        let look = self.look;
        self.skies
            .extend(bsp.textures.iter().zip(&surfaces).enumerate().map(
                |(slot, (texture, &surface))| {
                    let texture = texture.as_ref().filter(|_| surface == Surface::Sky)?;
                    palette_of(slot).sky_of(texture, bsp.version, look)
                },
            ));
        self.skies.push(None);
        self.animations.extend(bsp.textures.iter().map(|texture| {
            let animation = texture.as_ref()?.animation?;
            Some(Animation {
                total: u32::try_from(animation.total).ok().filter(|&t| t > 0)?,
                min: u32::try_from(animation.min).ok()?,
                max: u32::try_from(animation.max).ok()?,
                next: TextureIndex::new(animation.next.saturating_add(base)),
            })
        }));
        self.animations.push(None);
        self.surfaces.extend(surfaces);
        self.by_texture.extend(by_texture);
        Ok(())
    }

    /// The mesh of everything added.
    #[must_use]
    pub fn finish(self) -> MapMesh {
        let (width, height) = self.atlas.size();
        let bounds = self.bounds.unwrap_or(Bounds::at(Vec3::ZERO));
        let mut mesh = MapMesh {
            vertices: Vec::new(),
            indices: Vec::new(),
            batches: Vec::new(),
            textures: self.textures,
            splits: self.splits,
            skies: self.skies,
            animations: self.animations,
            lightmap: self.atlas.image(&LightStyles::unset()),
            lightmaps: self.atlas.clone(),
            bounds,
            models: self.models.clone(),
            look: self.look,
            surfaces: self.look.surfaces(),
            lightdata: self.world_light.unwrap_or_default(),
        };
        // REND-2.7: "`cl.worldmodel->haslitwater`"; `r_litwater` is the frame's (`View::water`).
        let water = self.world_water.unwrap_or(LitWater::Unlit);
        // REND-1.11: the world's batches, then each entity's.
        for model in (0..self.models.len()).map(ModelIndex::new) {
            for (slot, polygons) in self.by_texture.iter().enumerate() {
                let first = u32_of(mesh.indices.len());
                for polygon in polygons.iter().filter(|p| p.model == model) {
                    polygon.emit(&mut mesh, (width, height), water);
                }
                let count = u32_of(mesh.indices.len()).saturating_sub(first);
                if count > 0 {
                    mesh.batches.push(Batch {
                        texture: TextureIndex::new(slot),
                        surface: self.surfaces.get(slot).copied().unwrap_or(Surface::Lit),
                        first,
                        count,
                        model,
                    });
                }
            }
        }
        mesh
    }
}

/// A face on its way into the mesh.
#[derive(Clone, Debug)]
struct Polygon {
    corners: Vec<[f32; 3]>,
    /// Its model.
    model: ModelIndex,
    texinfo: Texinfo,
    size: [f32; 2],
    texturemins: [i16; 2],
    /// The face's texel position in the atlas, `light_s` and `light_t`; none for a face with
    /// no lightmap, which takes the full-bright texel (REND-1.6, REND-1.14).
    place: Option<[usize; 2]>,
    /// How it is drawn.
    surface: Surface,
    /// Its texture's Quake 64 `shift` (BSP-25.2), 0 for none.
    shift: u32,
}

impl Polygon {
    /// REND-1.17: QuakeSpasm's "`// Q64 RERELEASE texture shift`" of a face
    /// `BuildSurfaceDisplayList` builds, one not drawn tiled: each texture coordinate
    /// "`/= ( 2 * fa->texinfo->texture->shift)`" when the shift is above 0.
    fn shifted(&self, coordinates: [f32; 2]) -> [f32; 2] {
        if self.shift == 0 {
            return coordinates;
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "spec REND-1.17: C converts the unsigned `2 * shift` to float to divide"
        )]
        let divisor = self.shift.wrapping_mul(2) as f32;
        coordinates.map(|coordinate| coordinate / divisor)
    }

    /// REND-1.1 to REND-1.3: the face's vertices and a fan of triangles over them; a liquid
    /// with its lightmap's coordinates when `water` draws it lit, else [`NO_LIGHTMAP`]
    /// (REND-2.7).
    fn emit(&self, mesh: &mut MapMesh, (width, height): (f32, f32), water: LitWater) {
        let base = u32_of(mesh.vertices.len());
        for corner in &self.corners {
            let s = texture_coordinate(Vec3::from(*corner), self.texinfo.vecs[0]);
            let t = texture_coordinate(Vec3::from(*corner), self.texinfo.vecs[1]);
            let texture = match self.surface {
                Surface::Lit => self.shifted([s / self.size[0], t / self.size[1]]),
                // REND-2.2: the raw dot products, without the offset; REND-1.17: a liquid
                // `BuildSurfaceDisplayList` builds, with a lightmap, shifted.
                Surface::Turbulent(_) => {
                    let raw = [s - self.texinfo.vecs[0][3], t - self.texinfo.vecs[1][3]];
                    match self.place {
                        Some(_) => self.shifted(raw),
                        None => raw,
                    }
                }
                // REND-2.3: the sky's coordinates come from the eye, in the shader.
                Surface::Sky => [0.0, 0.0],
            };
            let place = match (self.surface, water) {
                (Surface::Turbulent(_), LitWater::Unlit) => None,
                _ => self.place,
            };
            let light = match place {
                Some([column, row]) => [
                    (s - f32::from(self.texturemins[0])
                        + f32_of_usize(column) * LIGHTMAP_TEXEL
                        + LIGHTMAP_TEXEL / 2.0)
                        / (width * LIGHTMAP_TEXEL),
                    (t - f32::from(self.texturemins[1])
                        + f32_of_usize(row) * LIGHTMAP_TEXEL
                        + LIGHTMAP_TEXEL / 2.0)
                        / (height * LIGHTMAP_TEXEL),
                ],
                None if self.surface.drawn_as(Surface::Turbulent(Liquid::Blended)) => NO_LIGHTMAP,
                // The full-bright texel's centre.
                None => [0.5 / width, 0.5 / height],
            };
            mesh.vertices.push(Vertex {
                position: *corner,
                texture,
                light,
            });
        }
        let count = u32_of(self.corners.len());
        for i in 1..count.saturating_sub(1) {
            mesh.indices.extend([
                base,
                base.saturating_add(i),
                base.saturating_add(i).saturating_add(1),
            ]);
        }
    }
}

/// REND-1.1: a face's vertices in order: for a surfedge `lindex > 0` edge `lindex`'s first
/// vertex, otherwise edge `-lindex`'s second, as `BuildSurfaceDisplayList` reads them. A
/// reference outside the lumps ends the polygon there.
fn corners(face: &Face, bsp: &Bsp<'_>) -> Vec<[f32; 3]> {
    let mut out = Vec::with_capacity(face.numedges);
    for i in 0..face.numedges {
        let Some(&lindex) = bsp.surfedges.get(face.firstedge.saturating_add(i)) else {
            break;
        };
        let (edge, end) = if lindex > 0 {
            (lindex, 0)
        } else {
            (lindex.saturating_neg(), 1)
        };
        let vertex = usize::try_from(edge)
            .ok()
            .and_then(|e| bsp.edges.get(e))
            .and_then(|e| e.get(end))
            .and_then(|&v| usize::try_from(v).ok())
            .and_then(|v| bsp.vertexes.get(v));
        let Some(vertex) = vertex else {
            break;
        };
        out.push(*vertex);
    }
    out
}

/// `DotProduct (vec, vecs[n]) + vecs[n][3]` (REND-1.2).
fn texture_coordinate(v: Vec3, [x, y, z, offset]: [f32; 4]) -> f32 {
    v.dot(Vec3::new(x, y, z)) + offset
}

/// Where one face's light comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
enum FaceLight {
    /// A map with no lighting lump: full bright, whatever the styles (REND-1.13).
    Full,
    /// No samples (`lightofs` of -1): black (REND-1.5).
    Dark,
    /// The face's styles and, for each, its samples: grey from the lighting lump, summed as
    /// GLQuake does (REND-5.4), or coloured from a `.lit` file, summed as QuakeSpasm does
    /// (REND-6.4).
    Samples {
        styles: Vec<u8>,
        maps: Vec<Vec<[u8; 3]>>,
        colour: Colour,
    },
}

/// Whether a face's samples are the lighting lump's grey or colour: a `.lit` file's, or the
/// RGB of a Half-Life or Quake 64 BSP's lighting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Colour {
    Grey,
    Lit,
}

/// A BSP's light as QuakeSpasm's `Mod_LoadLighting` leaves it, `lightdata`, and whether its
/// samples are grey (REND-6.3, BSP-22.3, BSP-25.5).
struct LightData {
    rgb: Vec<u8>,
    colour: Colour,
}

impl LightData {
    /// `bsp`'s light, from `lit` when its `.lit` is used.
    fn of(bsp: &Bsp<'_>, lit: Option<&Lit<'_>>) -> Self {
        let colour = match (lit, bsp.version) {
            (Some(_), _) | (None, BspVersion::Valve | BspVersion::Quake64) => Colour::Lit,
            (None, BspVersion::Bsp29 | BspVersion::Bsp2Psb | BspVersion::Bsp2) => Colour::Grey,
        };
        Self {
            rgb: bsp.light_data(lit),
            colour,
        }
    }

    /// Where `face`'s light comes from (REND-1.13, REND-1.5, REND-6.3): its samples from
    /// "`lightdata + (lofs * 3)`", or the version's start, three bytes each.
    fn face(&self, face: &Face, bsp: &Bsp<'_>) -> FaceLight {
        // "set to full bright if no light data"
        if self.rgb.is_empty() {
            return FaceLight::Full;
        }
        let (Some(start), Some(_)) = (
            bsp.version.lightdata_start(face.lightofs),
            bsp.face_samples(face),
        ) else {
            return FaceLight::Dark;
        };
        let [smax, tmax] = face.lightmap_size;
        let size = smax.saturating_mul(tmax).max(1);
        let styles: Vec<u8> = face
            .styles
            .iter()
            .copied()
            .take(face.style_count())
            .collect();
        let maps = (0..styles.len())
            .map(|map| {
                (0..size)
                    .map(|i| {
                        let at = map
                            .saturating_mul(size)
                            .saturating_add(i)
                            .saturating_mul(BSP_LIGHTDATA_BYTES)
                            .saturating_add(start);
                        self.rgb
                            .get(at..at.saturating_add(RGB))
                            .and_then(|triple| <[u8; BSP_LIGHTDATA_BYTES]>::try_from(triple).ok())
                            .unwrap_or_default()
                    })
                    .collect()
            })
            .collect();
        FaceLight::Samples {
            styles,
            maps,
            colour: self.colour,
        }
    }
}

/// One face's light and where it is in the atlas.
#[derive(Clone, Debug, PartialEq)]
struct PlacedLight {
    at: [usize; 2],
    size: [usize; 2],
    light: FaceLight,
    /// The face's plane, for the lights' distance (REND-7.2).
    plane: (Vec3, f32),
    /// The texinfo's vectors, for a light's impact in texture coordinates (REND-7.2).
    vecs: [[f32; 4]; 2],
    texturemins: [i16; 2],
}

/// One node of a model's tree as `R_MarkLights` walks it: its plane, its children (a leaf
/// when negative) and the atlas slots of its faces (REND-7.1).
#[derive(Clone, Debug, PartialEq)]
struct LightNode {
    plane: (Vec3, f32),
    children: [i32; 2],
    faces: Vec<usize>,
}

/// The side of the blocks the atlas is cut into for writing its changes, QuakeSpasm's
/// `LMBLOCK_WIDTH` and `LMBLOCK_HEIGHT` (Quake/glquake.h at sezero/quakespasm@c9c8ee98: 256)
/// (REND-5.7).
const LIGHTMAP_BLOCK: usize = 256;

/// The rectangle of each atlas block the faces made again cover, as QuakeSpasm grows a
/// lightmap's `rectchange` to each face it builds (REND-5.7): keyed by the block of a face's
/// top left texel, each as left, top, right and bottom.
#[derive(Default)]
struct Changes(std::collections::BTreeMap<[usize; 2], [usize; 4]>);

impl Changes {
    /// The face at `at`, `size` texels, made again.
    fn add(&mut self, at: [usize; 2], size: [usize; 2]) {
        let [x, y] = at;
        let [right, bottom] = [x.saturating_add(size[0]), y.saturating_add(size[1])];
        let block = [x, y].map(|n| n.checked_div(LIGHTMAP_BLOCK).unwrap_or(0));
        self.0
            .entry(block)
            .and_modify(|[l, t, r, b]| {
                *l = (*l).min(x);
                *t = (*t).min(y);
                *r = (*r).max(right);
                *b = (*b).max(bottom);
            })
            .or_insert([x, y, right, bottom]);
    }

    /// Each rectangle's texels in `atlas`, clipped to it.
    fn patches(&self, atlas: &Image) -> Vec<LightmapPatch> {
        let width = usize::try_from(atlas.width).unwrap_or(0);
        let height = usize::try_from(atlas.height).unwrap_or(0);
        let mut patches = Vec::with_capacity(self.0.len());
        for &[left, top, right, bottom] in self.0.values() {
            let (right, bottom) = (right.min(width), bottom.min(height));
            let mut rgba = Vec::new();
            for row in top..bottom {
                let start = row
                    .saturating_mul(width)
                    .saturating_add(left)
                    .saturating_mul(RGBA_BYTES);
                let end = row
                    .saturating_mul(width)
                    .saturating_add(right)
                    .saturating_mul(RGBA_BYTES);
                if let Some(texels) = atlas.rgba.get(start..end) {
                    rgba.extend_from_slice(texels);
                }
            }
            let (Ok(x), Ok(y), Ok(w), Ok(h)) = (
                u32::try_from(left),
                u32::try_from(top),
                u32::try_from(right.saturating_sub(left)),
                u32::try_from(bottom.saturating_sub(top)),
            ) else {
                continue;
            };
            patches.push(LightmapPatch {
                at: [x, y],
                image: Image {
                    width: w,
                    height: h,
                    rgba,
                },
            });
        }
        patches
    }
}

/// The nodes of one BSP added to the mesh, and the root of each of its models drawn: the
/// world's, and each brush model's `hulls[0].firstclipnode` (REND-7.1, REND-7.5).
#[derive(Clone, Debug, PartialEq)]
struct Tree {
    nodes: Vec<LightNode>,
    roots: Vec<i32>,
}

impl Tree {
    fn new(bsp: &Bsp<'_>, slots: &[Option<usize>], roots: Vec<i32>) -> Self {
        let nodes = bsp
            .nodes
            .iter()
            .map(|node| {
                let plane = bsp
                    .planes
                    .get(node.planenum)
                    .map_or((Vec3::ZERO, 0.0), |p| (Vec3::from(p.normal), p.dist));
                let faces = (node.firstface..node.firstface.saturating_add(node.numfaces))
                    .filter_map(|n| slots.get(n).copied().flatten())
                    .collect();
                LightNode {
                    plane,
                    children: node.children,
                    faces,
                }
            })
            .collect();
        Self { nodes, roots }
    }

    /// `R_MarkLights`: sets `bit` in `marks` for each face of `faces` on a node the light's
    /// sphere straddles that the light reaches, down from `root` (REND-7.1, REND-7.6). A tree
    /// is never deeper than its node count; a cycle in a damaged one ends there.
    fn mark(
        &self,
        light: &DynamicLight,
        bit: u64,
        root: i32,
        (faces, marks): (&[PlacedLight], &mut [u64]),
        depth: usize,
    ) {
        // "if (node->contents < 0) return": a leaf.
        let Some(node) = usize::try_from(root).ok().and_then(|n| self.nodes.get(n)) else {
            return;
        };
        let Some(depth) = depth.checked_sub(1) else {
            return;
        };
        let (normal, dist) = node.plane;
        let dist = light.origin.dot(normal) - dist;
        let [front, back] = node.children;
        if dist > light.radius {
            self.mark(light, bit, front, (faces, marks), depth);
            return;
        }
        if dist < -light.radius {
            self.mark(light, bit, back, (faces, marks), depth);
            return;
        }
        for &face in &node.faces {
            if !faces.get(face).is_some_and(|placed| placed.reaches(light)) {
                continue;
            }
            if let Some(mark) = marks.get_mut(face) {
                *mark |= bit;
            }
        }
        self.mark(light, bit, front, (faces, marks), depth);
        self.mark(light, bit, back, (faces, marks), depth);
    }
}

/// Every face's light, packed into rows of one texture with a full-bright texel at its corner
/// for the faces that have no lightmap, and made into an image for the light styles' values
/// at a time (REND-1.3 to REND-1.6, REND-5, REND-6).
#[derive(Clone, Debug, PartialEq)]
pub struct Lightmaps {
    faces: Vec<PlacedLight>,
    /// The next free column of the current row, the row's top and its height.
    cursor: [usize; 3],
    height: usize,
    /// The styles the image was last made for.
    applied: LightStyles,
    /// Each BSP's nodes, which the dynamic lights are pushed through (REND-7.1).
    trees: Vec<Tree>,
    /// Each face's light bits in the image last made (REND-7.1).
    marks: Vec<u64>,
    /// The look, whose GLQuake reads a grey sum signed (REND-5.4).
    look: Look,
    /// How far a texel's sum is shifted (REND-13.19, REND-13.15).
    overbright: Overbright,
}

/// The tallest atlas, the height every GPU wgpu supports.
const ATLAS_MAX_HEIGHT: usize = 8192;

impl Lightmaps {
    pub(crate) fn new(look: Look) -> Self {
        Self {
            look,
            overbright: look.surfaces().overbright,
            faces: Vec::new(),
            cursor: [1, 0, 1],
            height: 1,
            applied: LightStyles::unset(),
            trees: Vec::new(),
            marks: Vec::new(),
        }
    }

    /// The look and the shift a texel's sum is made with.
    const fn light(&self) -> (Look, Overbright) {
        (self.look, self.overbright)
    }

    /// `R_PushDlights`: each live light (radius not 0) pushed through every model's nodes;
    /// each face's bits, one per light, in the lights' order, the first 32 (REND-7.1,
    /// REND-7.5).
    /// No marks at all, an empty list, when no light is live: a face with no mark has none.
    fn mark_lights(&self, lights: &[DynamicLight]) -> Vec<u64> {
        let live = lights
            .iter()
            .take(REND_MAX_DLIGHTS)
            .any(|light| light.radius != 0.0);
        if !live {
            return Vec::new();
        }
        let mut marks = vec![0_u64; self.faces.len()];
        for (i, light) in lights.iter().take(REND_MAX_DLIGHTS).enumerate() {
            if light.radius == 0.0 {
                continue;
            }
            let bit = 1_u64 << u32::try_from(i).unwrap_or(0);
            for tree in &self.trees {
                for &root in &tree.roots {
                    tree.mark(
                        light,
                        bit,
                        root,
                        (&self.faces, &mut marks),
                        tree.nodes.len(),
                    );
                }
            }
        }
        marks
    }

    /// Places `face`'s lightmap, its samples from `bsp`'s `light`; returns its position
    /// (REND-1.3).
    fn place(
        &mut self,
        face: &Face,
        bsp: &Bsp<'_>,
        light: &LightData,
    ) -> Result<[usize; 2], MeshError> {
        let [smax, tmax] = face.lightmap_size;
        let [mut column, mut top, mut row_height] = self.cursor;
        if column.saturating_add(smax) > ATLAS_WIDTH {
            column = 0;
            top = top.saturating_add(row_height);
            row_height = 0;
        }
        row_height = row_height.max(tmax);
        let bottom = top.saturating_add(row_height);
        if bottom > ATLAS_MAX_HEIGHT || smax > ATLAS_WIDTH {
            return Err(MeshError::AtlasTooLarge);
        }
        self.height = self.height.max(bottom);
        self.cursor = [column.saturating_add(smax), top, row_height];
        let plane = bsp
            .planes
            .get(face.planenum)
            .map_or((Vec3::ZERO, 0.0), |p| (Vec3::from(p.normal), p.dist));
        let vecs = bsp.texinfo.get(face.texinfo).map_or(NO_VECS, |t| t.vecs);
        self.faces.push(PlacedLight {
            at: [column, top],
            size: [smax, tmax],
            light: light.face(face, bsp),
            plane,
            vecs,
            texturemins: face.texturemins,
        });
        Ok([column, top])
    }

    fn size(&self) -> (f32, f32) {
        (f32_of_usize(ATLAS_WIDTH), f32_of_usize(self.height))
    }

    /// The atlas for `styles`: each texel's light in red, green and blue.
    #[must_use]
    pub fn image(&self, styles: &LightStyles) -> Image {
        self.image_with(styles, &[], &[])
    }

    /// The atlas for `styles` with `lights` added to the faces `marks` give bits for
    /// (REND-7.2).
    fn image_with(&self, styles: &LightStyles, lights: &[DynamicLight], marks: &[u64]) -> Image {
        let mut rgba = vec![0_u8; ATLAS_WIDTH.saturating_mul(self.height).saturating_mul(4)];
        if let Some(corner) = rgba.get_mut(..4) {
            corner.copy_from_slice(&[255; 4]);
        }
        for (index, face) in self.faces.iter().enumerate() {
            let bits = marks.get(index).copied().unwrap_or(0);
            face.blit(&face.texels(styles, lights, bits, self.light()), &mut rgba);
        }
        Image {
            width: u32_of(ATLAS_WIDTH),
            height: u32_of(self.height),
            rgba,
        }
    }
}

impl PlacedLight {
    /// Whether `styles` differ from `applied` in a style the face reads, as
    /// `R_RenderDynamicLightmaps` compares `cached_light` (REND-5.5).
    fn stale(&self, styles: &LightStyles, applied: &LightStyles) -> bool {
        match &self.light {
            FaceLight::Samples { styles: used, .. } => used
                .iter()
                .any(|&style| styles.scales(style) != applied.scales(style)),
            FaceLight::Full | FaceLight::Dark => false,
        }
    }

    /// Writes `texels`, the face's, where it sits in the atlas `rgba`.
    fn blit(&self, texels: &[[u8; 3]], rgba: &mut [u8]) {
        let [smax, tmax] = self.size;
        for t in 0..tmax {
            for s in 0..smax {
                let [r, g, b] = texels
                    .get(t.saturating_mul(smax).saturating_add(s))
                    .copied()
                    .unwrap_or_default();
                let at = self.at[1]
                    .saturating_add(t)
                    .saturating_mul(ATLAS_WIDTH)
                    .saturating_add(self.at[0])
                    .saturating_add(s)
                    .saturating_mul(RGBA_BYTES);
                if let Some(texel) = rgba.get_mut(at..at.saturating_add(RGBA_BYTES)) {
                    texel.copy_from_slice(&[r, g, b, CHANNEL_MAX]);
                }
            }
        }
    }

    /// The face's texels for `styles`, with the lights whose bits are in `bits` added
    /// (REND-7.2): `R_BuildLightMap`'s `blocklights`, then the shift and cap.
    fn texels(
        &self,
        styles: &LightStyles,
        lights: &[DynamicLight],
        bits: u64,
        light: (Look, Overbright),
    ) -> Vec<[u8; 3]> {
        let [smax, tmax] = self.size;
        let size = smax.saturating_mul(tmax);
        // "set to full bright if no light data" skips the dynamic lights too; its 255*256 is
        // 255 but in uHexen2's grey (H2-28.2).
        if self.light == FaceLight::Full {
            return vec![Colour::Grey.texels([FULL_BRIGHT_SUM; 3], light); size];
        }
        let (mut sums, colour) = self.light.sums(size, styles);
        for (i, light) in lights.iter().take(REND_MAX_DLIGHTS).enumerate() {
            if bits & (1_u64 << u32::try_from(i).unwrap_or(0)) == 0 {
                continue;
            }
            self.add_dynamic_light(light, &mut sums);
        }
        sums.iter().map(|&sum| colour.texels(sum, light)).collect()
    }

    /// Whether `light` comes near enough to the face to light it, as QuakeSpasm's
    /// `R_MarkLights` asks before marking it (REND-7.6): the light's impact on the plane,
    /// clamped to the face's extents in texture space, within the radius of the light.
    fn reaches(&self, light: &DynamicLight) -> bool {
        let (normal, plane_dist) = self.plane;
        let dist = light.origin.dot(normal) - plane_dist;
        let impact = light.origin - normal * dist;
        // "s = l+0.5;if (s < 0) s = 0;else if (s > surf->extents[0]) s = surf->extents[0];
        // s = l - s;": each float assigned to the int `s`, toward zero.
        let off = |vec: [f32; 4], size: usize, min: i16| -> f64 {
            let extent = truncate_i32(f32_of_usize(size.saturating_sub(1)) * TEXEL_UNITS);
            let [x, y, z, offset] = vec;
            let l = impact.dot(Vec3::new(x, y, z)) + offset - f32::from(min);
            let nearest = truncate_i32(l + HALF).clamp(0, extent.max(0));
            f64::from(truncate_i32(l - f32_of_i32(nearest)))
        };
        let [svec, tvec] = self.vecs;
        let [smax, tmax] = self.size;
        let [smin, tmin] = self.texturemins;
        let (s, t) = (off(svec, smax, smin), off(tvec, tmax, tmin));
        // The ints' squares in a double, so a far light cannot overflow them as C's ints do.
        let dist = f64::from(dist);
        let radius = f64::from(light.radius);
        s * s + t * t + dist * dist < radius * radius
    }

    /// `R_AddDynamicLights` for one light (REND-7.2).
    fn add_dynamic_light(&self, light: &DynamicLight, sums: &mut [[u32; 3]]) {
        let (normal, plane_dist) = self.plane;
        let dist = light.origin.dot(normal) - plane_dist;
        let rad = light.radius - dist.abs();
        if rad < light.minlight {
            return;
        }
        let minlight = rad - light.minlight;
        let impact = light.origin - normal * dist;
        let [[sx, sy, sz, s_offset], [tx, ty, tz, t_offset]] = self.vecs;
        let local = [
            impact.dot(Vec3::new(sx, sy, sz)) + s_offset - f32::from(self.texturemins[0]),
            impact.dot(Vec3::new(tx, ty, tz)) + t_offset - f32::from(self.texturemins[1]),
        ];
        let [smax, tmax] = self.size;
        for t in 0..tmax {
            // `td = local[1] - t*16`: the float assigned to an int, toward zero.
            let td = truncate_i32(local[1] - f32_of_usize(t) * TEXEL_UNITS).wrapping_abs();
            for s in 0..smax {
                let sd = truncate_i32(local[0] - f32_of_usize(s) * TEXEL_UNITS).wrapping_abs();
                let dist = if sd > td {
                    sd.wrapping_add(td >> 1)
                } else {
                    td.wrapping_add(sd >> 1)
                };
                let dist = f32_of_i32(dist);
                if dist < minlight
                    && let Some(sum) = sums.get_mut(t.saturating_mul(smax).saturating_add(s))
                {
                    // `blocklights` is unsigned: the float product is converted toward zero.
                    // REND-7.8: each channel by the light's colour, "`cred =
                    // cl_dlights[lnum].color[0] * 256.0f;`", 256 for white as GLQuake's.
                    for (channel, color) in sum.iter_mut().zip(light.color) {
                        let share = (rad - dist) * (color * DLIGHT_SCALE);
                        *channel = match light.kind {
                            LightKind::Bright => channel.wrapping_add(truncate_u32(share)),
                            // H2-20.6: "`bl[0] -= (int)(((brightness * cred) < bl[0]) ?
                            // (brightness * cred) : bl[0]);`", down to none.
                            LightKind::Dark => {
                                channel.wrapping_sub(truncate_u32(share.min(f32_of_u32(*channel))))
                            }
                        };
                    }
                }
            }
        }
    }
}

impl FaceLight {
    /// `R_BuildLightMap`'s `blocklights` for `styles` before the dynamic lights, and how
    /// they are read into texels: 0 for a face with no samples (REND-1.5), else the styles'
    /// sums (REND-1.13).
    fn sums(&self, size: usize, styles: &LightStyles) -> (Vec<[u32; 3]>, Colour) {
        match self {
            Self::Full => (vec![[FULL_BRIGHT_SUM; 3]; size], Colour::Grey),
            Self::Dark => (vec![[0_u32; 3]; size], Colour::Grey),
            Self::Samples {
                styles: used,
                maps,
                colour,
            } => {
                let mut sums = vec![[0_u32; 3]; size];
                for (&style, map) in used.iter().zip(maps) {
                    let scales = styles.scales(style);
                    for (sum, sample) in sums.iter_mut().zip(map) {
                        for ((channel, &value), scale) in sum.iter_mut().zip(sample).zip(scales) {
                            *channel = channel.wrapping_add(u32::from(value).wrapping_mul(scale));
                        }
                    }
                }
                (sums, *colour)
            }
        }
    }
}

/// C's float to int conversion toward zero, of a texel distance (REND-7.2).
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec REND-7.2: `td = local[1] - t*16` assigns the float to an int, toward zero"
)]
fn truncate_i32(value: f32) -> i32 {
    value as i32
}

/// C's float to unsigned conversion of a light's addition to `blocklights` (REND-7.2); the
/// value is never negative, since `dist < minlight <= rad`. Named so the `#[expect]` for the
/// cast stands on this one conversion rather than on the whole of `add_dynamic_light`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "spec REND-7.2: `blocklights[...] += (rad - dist)*256` converts the float to unsigned"
)]
fn truncate_u32(value: f32) -> u32 {
    value as u32
}

#[expect(
    clippy::cast_precision_loss,
    reason = "spec H2-20.6: `(brightness * cred) < bl[0]` converts the unsigned sum to float"
)]
const fn f32_of_u32(value: u32) -> f32 {
    value as f32
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a texel distance in units, far below f32's exact range"
)]
const fn f32_of_i32(value: i32) -> f32 {
    value as f32
}

impl Colour {
    /// A texel from its channels' sums in `look`, shifted as `overbright` says. H2-28.2:
    /// uHexen2's RGBA lightmap, with `gl_coloredlight` 0, is grey: each channel shifted and
    /// capped, then "`t = (int) ((float)q * 0.33f + (float)s * 0.33f + (float)r * 0.33f);`"
    /// in red, blue, green order, at most 252, so its "`if (t > 255)`" never holds.
    fn texels(self, sum: [u32; 3], light: (Look, Overbright)) -> [u8; 3] {
        match light.0 {
            Look::Hexen2 => {
                let [q, r, s] = sum.map(|channel| f32::from(self.texel(channel, light)));
                let t = truncate_i32(q * UHEXEN2_GREY + s * UHEXEN2_GREY + r * UHEXEN2_GREY);
                let grey = u8::try_from(t).unwrap_or(u8::MAX);
                [grey, grey, grey]
            }
            Look::GlQuake | Look::QuakeSpasm => sum.map(|channel| self.texel(channel, light)),
        }
    }

    /// One channel's texel from its sum in `look`, shifted as `overbright` says.
    fn texel(self, sum: u32, (look, overbright): (Look, Overbright)) -> u8 {
        match (look, self) {
            // REND-5.4: GLQuake reads the sum into a signed `t`, shifts it and caps it at
            // 255; the GL texture keeps the low byte of what is left.
            (Look::GlQuake, Self::Grey) => {
                let t = sum.cast_signed() >> LIGHT_SHIFT;
                u8::try_from(t.min(255).rem_euclid(256)).unwrap_or(u8::MAX)
            }
            // REND-6.4: QuakeSpasm shifts the unsigned sum and caps it at 255; REND-13.19: by
            // 8 with `gl_overbright`, grey or coloured; H2-28.2: uHexen2's RGBA lightmap by 7,
            // "`q >>= 7;`" and "`if (q > 255) q = 255;`".
            (Look::GlQuake, Self::Lit) | (Look::QuakeSpasm | Look::Hexen2, _) => {
                u8::try_from(sum >> overbright.light_shift()).unwrap_or(u8::MAX)
            }
        }
    }
}

/// The first fullbright index: "`if (*pixels++ > 223)`" (`Mod_CheckFullbrights`, REND-13.24).
const FULLBRIGHT_FIRST: u8 = 224;

/// `Mod_CheckFullbrightsValve`'s test of a texture with a palette of its own (REND-13.22):
/// "`name[0] == '~' || (name[2] == '~' && name[0] == '+')`", an animation's frame keeping the
/// mark after its `+` and frame character.
fn valve_fullbright_name(name: &[u8]) -> bool {
    matches!(name, [b'~', ..] | [b'+', _, b'~', ..])
}

/// The side of a sky layer, `R_InitSky`'s 128 by 128.
const SKY_LAYER: usize = 128;

/// The first character of a fence texture's name: "`if (tx->name[0] == '{')`" (REND-13.26).
const FENCE_MARK: u8 = b'{';

/// The size `Sky_LoadTexture` expects of a sky, "256*128" (REND-13.25).
const SKY_SIZE: (u32, u32) = (256, 128);

/// The palette index `TexMgr_LoadPalette` makes transparent: "`255 is transparent`"
/// (REND-13.25).
const TRANSPARENT: u8 = 255;

/// The size `Sky_LoadTextureQ64` expects of a Quake 64 sky, "32*64" (REND-2.8).
const QUAKE64_SKY_SIZE: (u32, u32) = (32, 64);

/// The alpha of every texel of a Quake 64 sky's alpha layer, `front_rgba[p++] = 128;`
/// (REND-2.8).
const QUAKE64_SKY_ALPHA: u8 = 128;

/// The texture `base` is drawn as at `time` seconds (REND-2.1): its frame for
/// `(int)(time*10) % anim_total`, following `next` from the base through `animations`.
#[must_use]
pub fn frame(animations: &[Option<Animation>], base: TextureIndex, time: f32) -> TextureIndex {
    let Some(Some(first)) = animations.get(base.get()) else {
        return base;
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "spec REND-2.1: GLQuake's (int)(cl.time*10), never negative here"
    )]
    let tenths = (time.max(0.0) * 10.0) as u32;
    let relative = tenths.checked_rem(first.total).unwrap_or(0);
    let mut texture = base;
    // GLQuake stops on a cycle longer than 100 with "infinite cycle".
    for _ in 0..100 {
        match animations.get(texture.get()) {
            Some(Some(a)) if a.min > relative || a.max <= relative => texture = a.next,
            _ => return texture,
        }
    }
    base
}

/// REND-3.2: the mip levels GLQuake uploads for a world texture: `image` point-sampled up to
/// powers of two (`GL_ResampleTexture`), then each level the 2 by 2 average of the one above
/// down to 1 by 1 (`GL_MipMap`), largest first.
#[must_use]
pub(crate) fn mip_levels(image: &Image) -> Vec<Image> {
    let (mut width, mut height) = (power_of_two(image.width), power_of_two(image.height));
    let mut scaled = resample(image, width, height);
    let mut levels = vec![Image {
        width,
        height,
        rgba: scaled.clone(),
    }];
    while width > 1 || height > 1 {
        mip_map(&mut scaled, width, height);
        width = (width >> 1).max(1);
        height = (height >> 1).max(1);
        let bytes = usize::try_from(width.saturating_mul(height).saturating_mul(4)).unwrap_or(0);
        levels.push(Image {
            width,
            height,
            rgba: scaled.get(..bytes).map_or_default(<[u8]>::to_vec),
        });
    }
    levels
}

/// The first power of two that is `n` or more, as `GL_Upload32`'s `scaled_width <<= 1` loop
/// finds it.
fn power_of_two(n: u32) -> u32 {
    n.max(1).checked_next_power_of_two().unwrap_or(n)
}

/// `GL_ResampleTexture`: each row from `in + inwidth*(i*inheight/outheight)`, and each pixel
/// from it at `frac>>16`, `frac` starting at half of `fracstep = inwidth*0x10000/outwidth`.
fn resample(image: &Image, width: u32, height: u32) -> Vec<u8> {
    if (width, height) == (image.width, image.height) {
        return image.rgba.clone();
    }
    let (in_width, in_height) = (u64::from(image.width), u64::from(image.height));
    let fracstep = (in_width << 16).checked_div(u64::from(width)).unwrap_or(0);
    let mut out = Vec::with_capacity(
        usize::try_from(width.saturating_mul(height))
            .unwrap_or(0)
            .saturating_mul(4),
    );
    for i in 0..u64::from(height) {
        let row = in_width.saturating_mul(
            i.saturating_mul(in_height)
                .checked_div(u64::from(height))
                .unwrap_or(0),
        );
        let mut frac = fracstep >> 1;
        for _ in 0..width {
            let at = usize::try_from(row.saturating_add(frac >> 16).saturating_mul(4))
                .unwrap_or(usize::MAX);
            out.extend(
                image
                    .rgba
                    .get(at..at.saturating_add(4))
                    .unwrap_or(&[0, 0, 0, 255]),
            );
            frac = frac.saturating_add(fracstep);
        }
    }
    out
}

/// `GL_MipMap` on `scaled`, a level `width` by `height`: each output pixel the `>>2` average
/// of a 2 by 2 block, written from the start; with `height` 1 no row is averaged.
fn mip_map(scaled: &mut [u8], width: u32, height: u32) {
    let row = usize::try_from(width).unwrap_or(0).saturating_mul(4);
    let rows = usize::try_from(height >> 1).unwrap_or(0);
    let mut out = 0_usize;
    let mut input = 0_usize;
    let byte = |buffer: &[u8], at: usize| u16::from(buffer.get(at).copied().unwrap_or(0));
    for _ in 0..rows {
        let mut j = 0;
        while j < row {
            for c in 0..4 {
                let at = input.saturating_add(c);
                // Four bytes sum to at most 1020, which a u16 holds.
                let sum = [
                    at,
                    at.saturating_add(4),
                    at.saturating_add(row),
                    at.saturating_add(row).saturating_add(4),
                ]
                .into_iter()
                .fold(0_u16, |sum, i| sum.saturating_add(byte(scaled, i)));
                if let Some(slot) = scaled.get_mut(out.saturating_add(c)) {
                    *slot = u8::try_from(sum >> 2).unwrap_or(u8::MAX);
                }
            }
            out = out.saturating_add(4);
            input = input.saturating_add(8);
            j = j.saturating_add(8);
        }
        input = input.saturating_add(row);
    }
}

/// REND-1.14: the side `r_notexture_mip` has, by which a missing texture's coordinates are
/// divided, and the stand-in image's side in texels, one texel a unit.
const NOTEXTURE_SIDE: u32 = 32;
/// The side of one square of the stand-in's checker: half the image, as QuakeSpasm's 2 by 2
/// image stretched over it.
const NOTEXTURE_SQUARE: u32 = 16;
/// QuakeSpasm's checker's pink, `{159,91,83,255}`.
const NOTEXTURE_PINK: [u8; 4] = [159, 91, 83, 255];
/// Its black.
const NOTEXTURE_BLACK: [u8; 4] = [0, 0, 0, 255];

/// REND-1.14: `r_notexture_mip`'s image, the black and pink checker, pink at the top left and
/// bottom right.
pub(crate) fn notexture_image() -> Image {
    let rgba = (0..NOTEXTURE_SIDE)
        .flat_map(|row| {
            (0..NOTEXTURE_SIDE).flat_map(move |column| {
                let pink = (row < NOTEXTURE_SQUARE) == (column < NOTEXTURE_SQUARE);
                if pink {
                    NOTEXTURE_PINK
                } else {
                    NOTEXTURE_BLACK
                }
            })
        })
        .collect();
    Image {
        width: NOTEXTURE_SIDE,
        height: NOTEXTURE_SIDE,
        rgba,
    }
}

/// The image in the slot of a texture with no data, which no face draws: its faces draw with
/// the stand-in (REND-1.14).
fn black() -> Image {
    Image {
        width: 1,
        height: 1,
        rgba: vec![0, 0, 0, 255],
    }
}

/// A count as a float; every count here is far below 2^24, where floats stop being exact.
fn f32_of_usize(n: usize) -> f32 {
    u16::try_from(n).map_or(f32::MAX, f32::from)
}

fn f32_of(n: u32) -> f32 {
    u16::try_from(n).map_or(f32::MAX, f32::from)
}

/// A count as an index; a mesh this large does not fit a GPU index buffer anyway.
pub(crate) fn u32_of(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
pub(crate) mod tests;
