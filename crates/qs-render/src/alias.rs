// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/gl_rmain.c, R_DrawAliasModel, R_SetupAliasFrame, GL_DrawAliasFrame, R_RotateForEntity
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/gl_model.c, Mod_FloodFillSkin, Mod_LoadAllSkins, Mod_LoadAliasGroup
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/gl_mesh.c, BuildTris
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/cl_main.c, CL_RelinkEntities
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/mathlib.c, anglemod
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/r_alias.c, GL_DrawAliasFrame, R_SetupAliasLighting, GLAlias_CreateShaders
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_model.c, Mod_CalcAliasBounds, Mod_SetExtraFlags
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_mesh.c, GLMesh_LoadVertexBuffer

//! Alias models, the `.mdl` monsters, weapons, items and torches, as GLQuake draws them
//! (REND-4): each skin through the palette, each frame's vertices turned and moved to the
//! entity and shaded by the light below it, as GLQuake or QuakeSpasm lights it (REND-13.21).

use qs_client::{
    DynamicLight, LightColor, Mixing, PlayerTexture, PoseBlend, SKIN_WIDTH, SkinSource, q_sqrt,
};
use qs_mdl::mdl::{IdLimits, MDL_EF_ROTATE, MDL_VERTEX_NORMALS, Mdl, MdlFrameEntry};
use qs_units::Vec3;

use crate::anorm_dots::{R_AVERTEXNORMAL_DOTS, SHADEDOT_QUANT};
use crate::gpu::EntityPass;
use crate::hexen2::{Facing, Glow, Rotates, SkinBlend, SkinTexels, SkinUpload, Stretch, Turn};
use crate::material::PassState;
use crate::mesh::{Image, Palette};
use crate::surfaces::{Fullbrights, Overbright, Surfaces};
use crate::{AXES, CHANNEL_MAX, FULL_TURN};

/// `ambientlight > 128` in `R_DrawAliasModel` (REND-4.7).
const AMBIENT_CAP: f32 = 128.0;
/// `ambientlight + shadelight > 192` (REND-4.7).
const SHADE_CAP: f32 = 192.0;
/// The light the torches are given, "make torches full light" (REND-4.7).
const TORCH_LIGHT: f32 = 256.0;
/// `shadelight = shadelight / 200.0` (REND-4.7), and Hexen II's RGBA build's
/// "`VectorScale(lightcolor, 1.0f / 200.0f, lightcolor)`" (H2-22.1).
pub(crate) const SHADE_SCALE: f32 = 200.0;
/// The models given full light (REND-4.7).
pub(crate) const TORCHES: [&str; 2] = ["progs/flame2.mdl", "progs/flame.mdl"];
/// The third of QuakeSpasm's `MOD_FBRIGHTHACK` models, beside the torches (REND-13.21).
const BOSS: &str = "progs/boss.mdl";
/// `add = 72.0f - (lightcolor[0] + lightcolor[1] + lightcolor[2])`: "minimum light value on
/// gun (24)", over the three channels (REND-13.21).
const VIEW_MODEL_COLOR_FLOOR: f32 = 72.0;
/// `add = 24.0f - ...`: "minimum light value on players (8)" (REND-13.21).
const PLAYER_COLOR_FLOOR: f32 = 24.0;
/// `lightcolor[0] += add / 3.0f`: each channel's share of what a floor adds (REND-13.21).
const CHANNEL_SHARE: f32 = 3.0;
/// `add = 288.0f / (...)`: "clamp lighting so it doesn't overbright as much (96)"
/// (REND-13.21).
const OVERBRIGHT_COLOR_CAP: f32 = 288.0;
/// `lightcolor[0] = 256.0f`: "hack up the brightness when fullbrights but no overbrights
/// (256)" (REND-13.21).
const HACK_LIGHT: f32 = 256.0;
/// `VectorScale (lightcolor, 1.0f / 200.0f, lightcolor)` (REND-13.21).
const COLOR_SCALE: f32 = 1.0 / 200.0;
/// uHexen2's `R_DrawViewModel`: "`if (lightcolor[0] < 24) lightcolor[0] = 24;`" in each
/// channel, "`// always give some light on gun`" (H2-28.6).
const UHEXEN2_VIEW_MODEL_FLOOR: f32 = 24.0;
/// uHexen2's `Mod_LoadAliasModel` widens the vertices' bounds by 10 each way: "`mod->mins[2] =
/// aliasmins[2] - 10;`" (H2-28.6).
const UHEXEN2_BOUNDS_MARGIN: f32 = 10.0;
/// "map the normal coordinates in \[-1..1\] to \[-127..127\]" (REND-13.21).
const NORMAL_BYTE: f32 = 127.0;
/// `r_avertexnormal_dot`'s slope for a normal facing away from the light, "reproduces
/// anorm_dots within as reasonable a degree of tolerance" (REND-12.6).
const SHADE_AWAY: f32 = 13.0 / 44.0;
/// `radiansangle = (quantizedangle / 16.0) * 2.0 * 3.14159` (REND-12.6).
#[expect(
    clippy::approx_constant,
    reason = "spec REND-12.6: QuakeSpasm's literal 3.14159, not pi"
)]
const SHADE_PI: f32 = 3.14159;
const SHADE_STEPS: f32 = 16.0;
/// `if (e == &cl.viewent && ambientlight < 24)`: the view model's floor (REND-4.11).
const VIEW_MODEL_FLOOR: f32 = 24.0;
/// `if (ambientlight < 8)` for a player: the players' floor (REND-4.11).
const PLAYER_FLOOR: f32 = 8.0;
/// `(int)(cl.time*10) & 3`: a skin group's frames step ten times a second, over four slots
/// (REND-4.2).
pub(crate) const SKIN_RATE: f64 = 10.0;
/// The slots a skin has, `gl_texturenum[i][4]` (REND-4.2).
pub(crate) const SKIN_SLOTS: usize = 4;
/// GLQuakeWorld's player texture before `gl_playermip`: `gl_max_size.value < 512 ?
/// gl_max_size.value : 512` wide and `... < 256 ? ... : 256` high with `gl_max_size` at its
/// default, 1024 (QW-25.6).
const PLAYER_TEXTURE: (usize, usize) = (512, 256);
/// `tinwidth = 296; tinheight = 194;`: "real model width" (QW-25.6).
const PLAYER_TEXELS_WIDTH: usize = 296;
/// See [`PLAYER_TEXELS_WIDTH`].
const PLAYER_TEXELS_HEIGHT: usize = 194;
/// `0x10000`: the fraction's bits in `frac` and `fracstep`.
const FRAC_BITS: u32 = 16;
/// `FLOODFILL_FIFO_SIZE` (REND-4.1).
const FLOODFILL_FIFO_SIZE: usize = 0x1000;
/// The palette index `Mod_FloodFillSkin` uses as its visited marker (REND-4.1).
const TRANSPARENT: u8 = 255;

/// Why an alias model could not be drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AliasError {
    /// The file is not a model `qs-mdl` reads.
    Mdl(String),
    /// An MD5 mesh or its animation does not read, or they do not go together (REND-12.1).
    Md5(String),
}

impl core::fmt::Display for AliasError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Mdl(message) | Self::Md5(message) => f.write_str(message),
        }
    }
}

impl core::error::Error for AliasError {}

/// One corner of a model's triangles on the GPU.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AliasVertex {
    /// Its position in the map (REND-4.5).
    pub position: [f32; 3],
    /// Its skin coordinates (REND-4.3).
    pub texture: [f32; 2],
    /// How brightly it is lit in each channel, 0 to 1 (REND-4.8), or to 2 with
    /// `gl_overbright_models` (REND-13.21).
    pub shade: [f32; AXES],
    /// Its entity's alpha, 1 for opaque (REND-14.2).
    pub alpha: f32,
}

/// What an entity showing an alias model is drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AliasEntity {
    /// `origin`.
    pub origin: Vec3,
    /// `angles`: pitch, yaw and roll in degrees.
    pub angles: [f32; 3],
    /// `frame`.
    pub frame: usize,
    /// `skinnum`.
    pub skin: usize,
    /// The light it is drawn in (REND-4.11, REND-13.21).
    pub light: AliasLight,
    /// The poses it blends between (CLIENT-7.3), `None` to draw `frame` at the time as
    /// GLQuake does (REND-4.4).
    pub blend: Option<PoseBlend>,
    /// What floor its light has (REND-4.11).
    pub kind: AliasKind,
    /// `ENTALPHA_DECODE (e->alpha)`, 1 for opaque (REND-14.2).
    pub alpha: f32,
    /// `ENTSCALE_DECODE (e->scale)`, 1 for the model's own size (REND-14.3).
    pub scale: f32,
    /// Hexen II's stretch of the model in its own space (H2-22.3).
    pub stretch: Stretch,
    /// Hexen II's colour shade, `RTint`, `GTint` and `BTint`, white for none (H2-22.2).
    pub tint: [f32; AXES],
    /// How it is blended in the alpha pass when its skins are opaque (H2-22.7).
    pub skin_blend: SkinBlend,
    /// How it is turned (REND-4.5, H2-22.8).
    pub turn: Turn,
    /// The colours of the player whose model it is (FTEMAT-8.5).
    pub rows: PlayerRows,
    /// How FTE's server has it mixed with what is behind it (FTENET-10.1).
    pub mixing: Mixing,
}

/// The light an alias model is drawn in, as the look lights it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AliasLight {
    /// GLQuake's: `R_LightPoint` at its origin (REND-4.10), with the floors and the dynamic
    /// lights (REND-4.11), as the float `ambientlight`, which REND-4.7 caps.
    Ambient(f32),
    /// QuakeSpasm's: `lightcolor` after `R_SetupAliasLighting`, over 200, and
    /// `gl_overbright_models`, which doubles the lit skin (REND-13.21).
    Color {
        /// The colour.
        rgb: [f32; AXES],
        /// `gl_overbright_models`.
        overbright: Overbright,
    },
    /// Hexen II's light given rather than found: a rotating item's, `abslight` or a model
    /// light style's `shadelight`, neither capped nor floored (H2-22.1).
    Absolute(f32),
    /// `RF_FULLBRIGHT`: the model is as bright as its skin (FTENET-10.1).
    Full,
}

impl AliasLight {
    /// uHexen2's RGBA build's light (H2-28.6): `color`, `R_LightPointColor` at the model's
    /// middle or the view model's origin, each of the view model's channels raised to 24,
    /// then each dynamic light's `radius - VectorLengthFast (dist)` from `origin`, when above
    /// 0, times its colour added, the length `Q_sqrt`'s; nothing capped, over 200 and never
    /// doubled.
    #[must_use]
    pub fn uhexen2(
        color: LightColor,
        kind: AliasKind,
        origin: Vec3,
        lights: &[DynamicLight],
    ) -> Self {
        let mut rgb = color.rgb();
        if kind == AliasKind::ViewModel {
            rgb = rgb.map(|c| c.max(UHEXEN2_VIEW_MODEL_FLOOR));
        }
        for dlight in lights.iter().filter(|dlight| dlight.radius != 0.0) {
            let dist = origin - dlight.origin;
            let add = dlight.radius - q_sqrt(dist.dot(dist));
            if add > 0.0 {
                // "`lightcolor[0] += (cl_dlights[lnum].color[0] * add);`"
                for (c, color) in rgb.iter_mut().zip(dlight.color) {
                    *c += color * add;
                }
            }
        }
        Self::Color {
            rgb: rgb.map(|c| c * COLOR_SCALE),
            overbright: Overbright::Plain,
        }
    }

    /// The colour of a vertex whose normal's shade is `dot` on a model shaded as `shading`:
    /// GLQuake's `shadedots[...] * shadelight` (REND-4.8), QuakeSpasm's `LightColor *
    /// dot` (REND-13.21), each clamped to 0 to 1 as a vertex colour is, then QuakeSpasm's
    /// doubled with `gl_overbright_models`, "`result.rgb *= 2.0`", which is linear and so
    /// the same before the interpolation as after it. GLQuake's and Hexen II's given light
    /// take Hexen II's colour shade, `glColor4f_fp (r*l, g*l, b*l, ...)` (H2-22.2).
    pub(crate) fn shade(self, shading: Shading, dot: f32, tint: [f32; AXES]) -> [f32; AXES] {
        match self {
            Self::Ambient(light) => {
                tint.map(|t| (t * (dot * shading.light(light))).clamp(0.0, 1.0))
            }
            Self::Absolute(light) => {
                tint.map(|t| (t * (dot * (light / SHADE_SCALE))).clamp(0.0, 1.0))
            }
            Self::Color { rgb, overbright } => {
                rgb.map(|c| (c * dot).clamp(0.0, 1.0) * overbright.light_scale())
            }
            Self::Full => tint,
        }
    }

    /// The light on an entity that FTE's server gives `tint`. A light that is not a colour takes
    /// the entity's own tint in [`AliasLight::shade`].
    pub(crate) fn tinted(self, tint: [f32; AXES]) -> Self {
        match self {
            Self::Color { rgb, overbright } => {
                let [red, green, blue] = rgb;
                let [r, g, b] = tint;
                Self::Color {
                    rgb: [red * r, green * g, blue * b],
                    overbright,
                }
            }
            Self::Ambient(_) | Self::Absolute(_) | Self::Full => self,
        }
    }
}

/// Which entity an alias model is drawn for, which sets its light's floor (REND-4.11).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AliasKind {
    /// Any other entity: no floor.
    #[default]
    Other,
    /// The weapon in the player's hands, `cl.viewent`: a floor of 24.
    ViewModel,
    /// A player, entity 1 to `maxclients`: a floor of 8.
    Player,
}

impl AliasEntity {
    /// An entity at `origin` turned by `angles`, showing `frame` with `skin`, lit by `light`,
    /// drawn as GLQuake draws one.
    #[must_use]
    pub const fn new(
        origin: Vec3,
        angles: [f32; 3],
        frame: usize,
        skin: usize,
        light: f32,
    ) -> Self {
        Self {
            origin,
            angles,
            frame,
            skin,
            light: AliasLight::Ambient(light),
            blend: None,
            kind: AliasKind::Other,
            alpha: 1.0,
            scale: 1.0,
            stretch: Stretch::NONE,
            tint: [1.0; AXES],
            skin_blend: SkinBlend::Entity,
            turn: Turn::Quake,
            rows: PlayerRows::USUAL,
            mixing: Mixing::Over,
        }
    }

    /// How one whose skins say nothing of it is blended, and in which pass.
    pub(crate) fn blending(&self) -> (SkinBlend, EntityPass) {
        match self.mixing {
            Mixing::Over | Mixing::Through => (self.skin_blend, EntityPass::of(self.alpha)),
            Mixing::Added => {
                let state = PassState::default().mixed(Mixing::Added);
                (SkinBlend::Pass(state), EntityPass::Alpha)
            }
        }
    }
}

/// A frame's poses, `maliasframedesc_t` (REND-4.4).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Frame {
    first: usize,
    count: usize,
    interval: f32,
}

/// A triangle's corner: its vertex and its skin coordinates (REND-4.3).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Corner {
    vertex: usize,
    texture: [f32; 2],
}

/// An alias model ready to draw: its skins as images, its poses and its triangles.
#[derive(Clone, Debug, PartialEq)]
pub struct AliasModel {
    images: Vec<Image>,
    /// Each image's 8-bit texels, after `Mod_FloodFillSkin`, which a player's colours
    /// translate (REND-4.13).
    texels: Vec<Vec<u8>>,
    skins: Vec<[usize; SKIN_SLOTS]>,
    /// The last single skin's image, whose texels GLQuakeWorld keeps as `player_8bit_texels`
    /// (QW-25.6).
    base: Option<usize>,
    /// Each pose's vertices: position in the model and normal index.
    poses: Vec<Vec<(Vec3, u8)>>,
    frames: Vec<Frame>,
    corners: Vec<Corner>,
    rotates: bool,
    shading: Shading,
    /// How its triangles are blended, by its skins (H2-22.7).
    blend: SkinBlend,
    /// Whether it faces the eye (H2-22.8).
    facing: Facing,
    /// Its glow, Hexen II's (H2-22.11).
    glow: Option<Glow>,
    /// The header's `scale` and `scale_origin`, which Hexen II's stretch works from (H2-22.3).
    scale: Vec3,
    scale_origin: Vec3,
    /// `Mod_CalcAliasBounds`' `maxs[2]`: the highest of its poses' vertices (REND-13.21).
    top: f32,
    /// uHexen2's `(e->model->mins[2] + e->model->maxs[2]) / 2`, its bounds its poses'
    /// vertices widened by 10 (H2-28.6).
    middle: f32,
}

impl AliasModel {
    /// The model `name` (such as `progs/soldier.mdl`) read from `bytes`, its skins through
    /// `palette` by the game's rules, `upload`.
    ///
    /// # Errors
    ///
    /// [`AliasError::Mdl`] when `bytes` is not a model.
    pub fn read(
        name: &str,
        bytes: &[u8],
        palette: &Palette,
        upload: SkinUpload,
    ) -> Result<Self, AliasError> {
        let mdl = Mdl::read_for(bytes, IdLimits::Checked, upload.rules())
            .map_err(|e| AliasError::Mdl(e.message(name)))?;
        let header = &mdl.header;
        let texels_of = upload.texels(header.flags);
        let width = usize::try_from(header.skinwidth).unwrap_or(0);
        let height = usize::try_from(header.skinheight).unwrap_or(0);
        let SkinImages {
            images,
            texels,
            skins,
            base,
        } = palette.skin_images(bytes, &mdl, (width, height), texels_of);
        let mut poses: Vec<Vec<(Vec3, u8)>> = Vec::new();
        let mut frames = Vec::new();
        for entry in &mdl.frames {
            let (list, interval) = match entry {
                MdlFrameEntry::Single(frame) => (core::slice::from_ref(frame), 0.0),
                // REND-4.4: a group's interval is its first.
                MdlFrameEntry::Group {
                    frames, intervals, ..
                } => (frames.as_slice(), intervals.first().copied().unwrap_or(0.0)),
            };
            frames.push(Frame {
                first: poses.len(),
                count: list.len(),
                interval,
            });
            for frame in list {
                poses.push(
                    (0..frame.vertex_count())
                        .filter_map(|i| frame.vertex(i))
                        .map(|v| (Vec3::from(mdl.position(v)), v.lightnormalindex))
                        .collect(),
                );
            }
        }
        let (fw, fh) = (f32_of(width), f32_of(height));
        let corners = mdl
            .triangles
            .iter()
            .flat_map(|triangle| {
                let mdl = &mdl;
                (0..3).filter_map(move |corner| {
                    let vertex = *triangle.vertindex.get(corner)?;
                    // H2-10.8: the texture coordinate by the triangle's own index.
                    let t = mdl.stverts.get(*triangle.stindex.get(corner)?)?.t;
                    let s = mdl.skin_s(triangle, corner)?;
                    // REND-4.3: the texel's centre over the skin's size.
                    Some(Corner {
                        vertex,
                        texture: [(f32_of_i32(s) + 0.5) / fw, (f32_of_i32(t) + 0.5) / fh],
                    })
                })
            })
            .collect();
        Ok(Self {
            images,
            texels,
            skins,
            base,
            frames,
            corners,
            top: poses
                .iter()
                .flatten()
                // `q_max (loadmodel->maxs[k], v[k])`: `((a) > (b) ? (a) : (b))`.
                .fold(f32::MIN, |top: f32, &(position, _): &(Vec3, u8)| {
                    let z = position.z();
                    if top > z { top } else { z }
                }),
            middle: uhexen2_middle(poses.iter().flatten().map(|&(position, _)| position.z())),
            poses,
            rotates: header.flags & MDL_EF_ROTATE != 0,
            blend: texels_of.blend(),
            facing: upload.facing(header.flags),
            glow: upload.glow(name),
            shading: Shading::of(name),
            scale: Vec3::from(header.scale),
            scale_origin: Vec3::from(header.scale_origin),
        })
    }

    /// `maxs[2]`, the highest of its poses' vertices, `-FLT_MAX` with none (REND-13.21).
    #[must_use]
    pub const fn top(&self) -> f32 {
        self.top
    }

    /// uHexen2's height of its bounds' middle, where its light is found (H2-28.6).
    #[must_use]
    pub const fn middle(&self) -> f32 {
        self.middle
    }

    /// Whether it has `EF_ROTATE`, which Hexen II lights and floats (H2-22.1, H2-22.3).
    #[must_use]
    pub(crate) const fn rotation(&self) -> Rotates {
        if self.rotates {
            Rotates::Yes
        } else {
            Rotates::No
        }
    }

    /// How `entity`'s triangles of this model are blended, and in which pass (H2-22.7): a
    /// model whose skins have their own alpha always after the water, by them; another as the
    /// entity is, in the alpha pass when its alpha is below 1.
    #[must_use]
    pub fn blending(&self, entity: &AliasEntity) -> (SkinBlend, EntityPass) {
        match self.blend {
            SkinBlend::Entity => entity.blending(),
            own @ (SkinBlend::Texture | SkinBlend::Inverted) => (own, EntityPass::Alpha),
            own @ SkinBlend::Pass(_) => (own, EntityPass::of(entity.alpha)),
        }
    }

    /// Whether it faces the eye, Hexen II's `EF_FACE_VIEW` (H2-22.8).
    #[must_use]
    pub const fn facing(&self) -> Facing {
        self.facing
    }

    /// Its glow, Hexen II's (H2-22.11).
    pub(crate) const fn glow(&self) -> Option<Glow> {
        self.glow
    }

    /// Whether it is lit by the light at it or is a torch.
    #[must_use]
    pub const fn shading(&self) -> Shading {
        self.shading
    }

    /// Every skin image, each a texture to upload as a world texture is (REND-4.3).
    #[must_use]
    pub fn images(&self) -> &[Image] {
        &self.images
    }

    /// Every skin image's 8-bit texels, in the order of [`AliasModel::images`].
    pub(crate) fn texels(&self) -> &[Vec<u8>] {
        &self.texels
    }

    /// Skin `skin`'s first image, or skin 0's for a skin the model does not have, in the
    /// colours `colors` of a client slot, shirt in the high four bits and
    /// trousers in the low four, through `palette`: `R_TranslatePlayerSkin`'s table, the
    /// sixteen shirt colours from `TOP_RANGE` 16 and the trousers' from `BOTTOM_RANGE` 96
    /// moved to the chosen rows, a row from 128 on reversed (REND-4.13). `None` only if the
    /// model had no skins, which [`Self::read`] refuses.
    #[must_use]
    pub fn translated(&self, skin: usize, colors: i32, palette: &Palette) -> Option<Image> {
        let slots = self.skins.get(skin).or_else(|| self.skins.first())?;
        let image = slots.first().copied()?;
        let texels = self.texels.get(image)?;
        let base = self.images.get(image)?;
        let table = translation(colors);
        Some(Image {
            width: base.width,
            height: base.height,
            rgba: texels
                .iter()
                .flat_map(|&p| palette.rgba(table.get(usize::from(p)).copied().unwrap_or(p)))
                .collect(),
        })
    }

    /// GLQuakeWorld's `R_TranslatePlayerSkin` texture (QW-25.6) of `texture`: the top-left 296
    /// by 194 of its source, the player's skin read 320 wide or this model's last single skin
    /// read 296 wide, in its colours through `palette`, scaled to 512 by 256 shifted down by
    /// its `gl_playermip`, each row from `inwidth*(i*tinheight/scaled_height)` and each texel
    /// at `frac>>16` from `fracstep >> 1` by `fracstep = tinwidth*0x10000/scaled_width`.
    /// `None` for a shift that leaves no texel, which id's division by zero stops on.
    #[must_use]
    pub fn player_texture(&self, texture: &PlayerTexture, palette: &Palette) -> Option<Image> {
        let (original, inwidth): (&[u8], usize) = match &texture.source {
            SkinSource::Pic(pic) => (pic.texels(), SKIN_WIDTH),
            SkinSource::Base => (self.base_texels(), PLAYER_TEXELS_WIDTH),
        };
        palette.resampled(
            original,
            inwidth,
            (PLAYER_TEXELS_WIDTH, PLAYER_TEXELS_HEIGHT),
            &translation(texture.colors),
            texture.mip,
        )
    }

    /// Hexen II's `R_TranslatePlayerSkin` texture (H2-22.9): `texels`, a class model's last
    /// single skin, read this model's skin wide and high, through `table` and `palette`,
    /// scaled as [`Self::player_texture`] scales QuakeWorld's; `None` for a shift that leaves
    /// no texel.
    pub(crate) fn class_texture(
        &self,
        texels: &[u8],
        table: &[u8; PALETTE_SIZE],
        mip: i32,
        palette: &Palette,
    ) -> Option<Image> {
        let image = self.images.first()?;
        let size = (
            usize::try_from(image.width).ok()?,
            usize::try_from(image.height).ok()?,
        );
        palette.resampled(texels, size.0, size, table, mip)
    }

    /// The last single skin's 8-bit texels, GLQuakeWorld's and Hexen II's
    /// `player_8bit_texels` (QW-25.6, H2-22.9); empty for a model with none.
    pub(crate) fn base_texels(&self) -> &[u8] {
        self.base
            .and_then(|image| self.texels.get(image))
            .map_or(&[][..], Vec::as_slice)
    }

    /// Whether the model turns on its own, `EF_ROTATE` (REND-4.9).
    #[must_use]
    pub const fn rotates(&self) -> bool {
        self.rotates
    }

    /// Appends `entity`'s triangles at `time` seconds to `out`, and returns the index into
    /// [`Self::images`] they are drawn with (REND-4.2 to REND-4.8).
    pub fn draw(&self, entity: &AliasEntity, time: f64, out: &mut Vec<AliasVertex>) -> usize {
        let dots = shade_dots(entity.angles[1]);
        let vector = shade_vector(entity.angles[1]);
        // REND-4.4 or, blending, CLIENT-7.3: the two poses and how far between them.
        let (from, to, blend) = match entity.blend {
            Some(PoseBlend {
                previous,
                current,
                blend,
            }) => (previous, current, blend),
            None => {
                let pose = self.pose(entity.frame, time);
                (pose, pose, 0.0)
            }
        };
        let from = self.poses.get(from).map_or(&[][..], Vec::as_slice);
        let to = self.poses.get(to).map_or(from, Vec::as_slice);
        let iblend = 1.0 - blend;
        out.extend(self.corners.iter().filter_map(|corner| {
            let &(position1, normal1) = from.get(corner.vertex)?;
            let &(position2, normal2) = to.get(corner.vertex).unwrap_or(&(position1, normal1));
            // REND-4.8: GLQuake's `shadedots`; REND-13.21: QuakeSpasm's shader's dot with the
            // normal as its vertex buffer stores it, "`127 * r_avertexnormals[...]`" in a
            // `signed char`, read back over 127.
            let dot = |normal: u8| match entity.light {
                AliasLight::Ambient(_) | AliasLight::Absolute(_) | AliasLight::Full => {
                    dots.get(usize::from(normal)).copied().unwrap_or(0.0)
                }
                AliasLight::Color { .. } => {
                    MDL_VERTEX_NORMALS
                        .get(usize::from(normal))
                        .map_or(0.0, |n| {
                            normal_dot(
                                Vec3::from(n.map(|c| (NORMAL_BYTE * c).trunc() / NORMAL_BYTE)),
                                vector,
                            )
                        })
                }
            };
            // REND-4.12: `verts1->v[0]*iblend + verts2->v[0]*blend` for each axis, and the shade dots the same.
            let position = position1 * iblend + position2 * blend;
            let shade = dot(normal1) * iblend + dot(normal2) * blend;
            // H2-22.3: Hexen II's `tmatrix` in the model's own space.
            let position = entity
                .stretch
                .apply(position, self.scale, self.scale_origin);
            // REND-14.3: `R_RotateForEntity`'s `glScalef (scalefactor, ...)`, after the turn.
            let position = position.map(|c| c * entity.scale);
            Some(AliasVertex {
                // REND-4.5, H2-22.8: R_RotateForEntity's turn, or Hexen II's.
                position: entity
                    .turn
                    .place(entity.origin, entity.angles, position)
                    .get(),
                texture: corner.texture,
                shade: entity.light.shade(self.shading, shade, entity.tint),
                alpha: entity.alpha,
            })
        }));
        self.skin(entity.skin, time)
    }

    /// `R_SetupAliasFrame`: the pose of `frame` at `time` seconds, frame 0 for one the model
    /// does not have (REND-4.4).
    fn pose(&self, frame: usize, time: f64) -> usize {
        let Some(frame) = self.frames.get(frame).or_else(|| self.frames.first()) else {
            return 0;
        };
        // REND-4.4: a NaN interval, the one not above 0 that loads, holds the first pose. One
        // pose is its first at any time, `% 1`, so it needs no test of its own.
        if frame.interval.is_nan() {
            return frame.first;
        }
        let step = whole(time / f64::from(frame.interval));
        frame
            .first
            .saturating_add(step.checked_rem(frame.count).unwrap_or(0))
    }

    /// The image of skin `skin` at `time` seconds, skin 0 for one the model does not have
    /// (REND-4.2).
    fn skin(&self, skin: usize, time: f64) -> usize {
        let slots = self.skins.get(skin).or_else(|| self.skins.first());
        let slot = whole(time * SKIN_RATE) & (SKIN_SLOTS - 1);
        slots.and_then(|s| s.get(slot)).copied().unwrap_or(0)
    }
}

/// Whether a model is lit by the light at it or is a torch, which GLQuake gives full light
/// (REND-4.7), or the boss, which with the torches QuakeSpasm may (REND-13.21).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shading {
    /// Lit by the light at the entity.
    Lit,
    /// A torch: "make torches full light".
    Torch,
    /// `progs/boss.mdl`: lit in GLQuake, QuakeSpasm's `MOD_FBRIGHTHACK`.
    Boss,
}

impl Shading {
    /// The shading of the model `name`: a torch when it is one of `TORCHES`, the boss when it
    /// is `progs/boss.mdl`.
    #[must_use]
    pub fn of(name: &str) -> Self {
        if TORCHES.contains(&name) {
            Self::Torch
        } else if name == BOSS {
            Self::Boss
        } else {
            Self::Lit
        }
    }

    /// QuakeSpasm's `R_SetupAliasLighting` after the light point: `color`, the light at
    /// `origin` (REND-13.20), with each dynamic light's `radius - distance` when above 0
    /// added to every channel, raised to the view model's or a player's floor by adding a
    /// third of what the channels' sum lacks, scaled down to a sum of 288 with
    /// `gl_overbright_models`, set to 256 for a `MOD_FBRIGHTHACK` model with
    /// `gl_fullbrights` but not `gl_overbright_models`, then over 200 (REND-13.21).
    #[must_use]
    pub fn color(
        self,
        color: LightColor,
        kind: AliasKind,
        origin: Vec3,
        lights: &[DynamicLight],
        surfaces: Surfaces,
    ) -> AliasLight {
        let mut rgb = color.rgb();
        let sum = |[r, g, b]: [f32; AXES]| r + g + b;
        for dlight in lights {
            let add = dlight.radius - (origin - dlight.origin).length();
            if add > 0.0 {
                // `VectorMA (lightcolor, add, cl_dlights[i].color, lightcolor)`.
                for (c, color) in rgb.iter_mut().zip(dlight.color) {
                    *c += add * color;
                }
            }
        }
        let floor = match kind {
            AliasKind::ViewModel => Some(VIEW_MODEL_COLOR_FLOOR),
            AliasKind::Player => Some(PLAYER_COLOR_FLOOR),
            AliasKind::Other => None,
        };
        if let Some(floor) = floor {
            let add = floor - sum(rgb);
            if add > 0.0 {
                rgb = rgb.map(|c| c + add / CHANNEL_SHARE);
            }
        }
        if surfaces.models == Overbright::Doubled {
            let add = OVERBRIGHT_COLOR_CAP / sum(rgb);
            if add < 1.0 {
                rgb = rgb.map(|c| c * add);
            }
        }
        if surfaces.fullbrights == Fullbrights::Glow
            && surfaces.models == Overbright::Plain
            && self != Self::Lit
        {
            rgb = [HACK_LIGHT; AXES];
        }
        AliasLight::Color {
            rgb: rgb.map(|c| c * COLOR_SCALE),
            overbright: surfaces.models,
        }
    }

    /// `R_DrawAliasModel`'s `shadelight`: the light at the entity, capped as GLQuake caps it,
    /// the torches full light, over 200 (REND-4.7).
    #[must_use]
    pub fn light(self, light: f32) -> f32 {
        let ambient = light.min(AMBIENT_CAP);
        // "if (ambientlight + shadelight > 192) shadelight = 192 - ambientlight"
        let shade = match self {
            Self::Torch => TORCH_LIGHT,
            Self::Lit | Self::Boss => light.min(SHADE_CAP - ambient),
        };
        shade / SHADE_SCALE
    }
}

/// `R_DrawAliasModel`'s light before the caps: `R_LightPoint` at `origin`, `light`, raised
/// to the view model's floor of 24, then each dynamic light's `radius - distance` when above
/// 0 added, then a player's floor of 8, all in the float `ambientlight` (REND-4.11). The
/// caps and the torches are [`Shading::light`].
#[must_use]
pub(crate) fn entity_light(
    light: i32,
    kind: AliasKind,
    origin: Vec3,
    lights: &[DynamicLight],
) -> f32 {
    let mut light = f32_of_i32(light);
    if kind == AliasKind::ViewModel {
        light = light.max(VIEW_MODEL_FLOOR);
    }
    for dlight in lights {
        let add = dlight.radius - (origin - dlight.origin).length();
        if add > 0.0 {
            light += add;
        }
    }
    if kind == AliasKind::Player {
        light = light.max(PLAYER_FLOOR);
    }
    light
}

/// The row of `r_avertexnormal_dots` for a yaw of `yaw` degrees,
/// `((int)(yaw * (SHADEDOT_QUANT / 360.0))) & (SHADEDOT_QUANT - 1)` (REND-4.8).
fn shade_dots(yaw: f32) -> &'static [f32; 256] {
    let quant = u32::try_from(SHADEDOT_QUANT).map_or(f64::MAX, f64::from);
    let step = f64::from(yaw) * (quant / f64::from(FULL_TURN));
    let row = truncate(step) & i64::try_from(SHADEDOT_QUANT.saturating_sub(1)).unwrap_or(i64::MAX);
    let row = usize::try_from(row).unwrap_or(0);
    R_AVERTEXNORMAL_DOTS
        .get(row)
        .unwrap_or(&R_AVERTEXNORMAL_DOTS[0])
}

/// QuakeSpasm's `shadevector`: the yaw quantised to 16 steps as `shadedots` are, then
/// `(cos(-a), sin(-a), 1)` normalised (REND-12.6).
pub(crate) fn shade_vector(yaw: f32) -> Vec3 {
    let radians = (quantise(yaw) / SHADE_STEPS) * 2.0 * SHADE_PI;
    let (vector, _) = Vec3::new((-radians).cos(), (-radians).sin(), 1.0).normalize();
    vector
}

/// `((int)(yaw * (SHADEDOT_QUANT / 360.0))) & (SHADEDOT_QUANT - 1)`, in double as C
/// promotes it, then as the float `radiansangle` is made from.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "spec REND-12.6: C's (int) cast of the yaw's steps, then 0 to 15 as a float"
)]
fn quantise(yaw: f32) -> f32 {
    let steps = f64::from(yaw) * (f64::from(SHADE_STEPS) / f64::from(FULL_TURN));
    let mask = i64::try_from(SHADEDOT_QUANT.saturating_sub(1)).unwrap_or(0);
    ((steps as i64) & mask) as f32
}

/// `r_avertexnormal_dot`: `1 + dot * 13/44` for a normal facing away from the light, else
/// `1 + dot` (REND-12.6).
pub(crate) fn normal_dot(normal: Vec3, light: Vec3) -> f32 {
    let dot = normal.dot(light);
    if dot < 0.0 {
        1.0 + dot * SHADE_AWAY
    } else {
        1.0 + dot
    }
}

/// `R_RotateForEntity`: `position` turned by `turn[2]` about x, `turn[0]` about y and
/// `turn[1]` about z, then moved by `origin`, as `glRotatef` turns (REND-1.9, REND-4.5).
pub(crate) fn rotate_for_entity(origin: Vec3, turn: [f32; 3], position: Vec3) -> Vec3 {
    let [about_y, about_z, about_x] = turn.map(f32::to_radians);
    let [x, y, z] = position.get();
    let (y, z) = (
        y * about_x.cos() - z * about_x.sin(),
        y * about_x.sin() + z * about_x.cos(),
    );
    let (x, z) = (
        x * about_y.cos() + z * about_y.sin(),
        z * about_y.cos() - x * about_y.sin(),
    );
    let (x, y) = (
        x * about_z.cos() - y * about_z.sin(),
        x * about_z.sin() + y * about_z.cos(),
    );
    Vec3::new(x, y, z) + origin
}

/// `TOP_RANGE` and `BOTTOM_RANGE` (`WinQuake/render.h`): the first palette index of the
/// shirt's sixteen colours and of the trousers'.
const TOP_RANGE: usize = 16;
const BOTTOM_RANGE: usize = 96;
/// The palette's colours.
const PALETTE_SIZE: usize = 256;
/// A player's colours: the shirt in the high nibble, the trousers in the low, each naming a
/// row of 16 (REND-4.13, CLIENT-1.6).
const TOP_COLOR_MASK: i32 = 0xf0;
const BOTTOM_COLOR_MASK: i32 = 0x0f;
const COLOR_ROW_SHIFT: i32 = 4;
const COLOR_ROW_LENGTH: u8 = 16;
/// The rows from 128 on run backwards ("the artists made some backwards ranges").
const BACKWARDS_ROWS: u8 = 128;

/// The rows of the palette that the colours of a player's shirt and trousers are in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerRows {
    shirt: u8,
    trousers: u8,
}

impl PlayerRows {
    /// `TOP_DEFAULT` and `BOTTOM_DEFAULT`: those of what is no player's.
    pub const USUAL: Self = Self {
        shirt: 1,
        trousers: 6,
    };

    /// Those that `colors` names, the shirt's in the high four bits.
    pub(crate) fn of(colors: i32) -> Self {
        let shirt = (colors & TOP_COLOR_MASK) >> COLOR_ROW_SHIFT;
        Self {
            shirt: u8::try_from(shirt).unwrap_or(0),
            trousers: u8::try_from(colors & BOTTOM_COLOR_MASK).unwrap_or(0),
        }
    }

    /// `R_FetchPlayerColour`: the brightest colour of each row, the shirt's first.
    pub(crate) fn colors(self, palette: &Palette) -> [[f32; AXES]; 2] {
        [self.shirt, self.trousers].map(|row| {
            let first = row.saturating_mul(COLOR_ROW_LENGTH);
            let brightest = if first < BACKWARDS_ROWS {
                first.saturating_add(COLOR_ROW_LENGTH - 1)
            } else {
                first
            };
            let [red, green, blue, _] = palette.rgba(brightest);
            [red, green, blue].map(|channel| f32::from(channel) / f32::from(CHANNEL_MAX))
        })
    }
}

/// `R_TranslatePlayerSkin`'s table for the colours `colors`: every index itself, but the
/// shirt's and trousers' rows, each moved to its chosen row, a row from 128 on reversed ("the
/// artists made some backwards ranges.  sigh.") (REND-4.13).
fn translation(colors: i32) -> [u8; PALETTE_SIZE] {
    let mut table = [0_u8; PALETTE_SIZE];
    for (i, entry) in (0..=CHANNEL_MAX).zip(table.iter_mut()) {
        *entry = i;
    }
    let top = u8::try_from(colors & TOP_COLOR_MASK).unwrap_or(0);
    let bottom = u8::try_from((colors & BOTTOM_COLOR_MASK) << COLOR_ROW_SHIFT).unwrap_or(0);
    for i in 0..COLOR_ROW_LENGTH {
        let row = |start: u8| {
            if start < BACKWARDS_ROWS {
                start.saturating_add(i)
            } else {
                start.saturating_add(COLOR_ROW_LENGTH - 1).saturating_sub(i)
            }
        };
        let i = usize::from(i);
        if let Some(entry) = table.get_mut(TOP_RANGE.saturating_add(i)) {
            *entry = row(top);
        }
        if let Some(entry) = table.get_mut(BOTTOM_RANGE.saturating_add(i)) {
            *entry = row(bottom);
        }
    }
    table
}

impl Palette {
    /// `R_TranslatePlayerSkin`'s scaling, QuakeWorld's (QW-25.6) and Hexen II's (H2-22.9):
    /// the top-left `region` of `original`, rows `inwidth` long, through `table`, scaled to
    /// 512 by 256 shifted down by `mip`, each row from `inwidth*(i*inheight/scaled_height)`
    /// and each texel at `frac>>16` from `fracstep >> 1` by `fracstep =
    /// tinwidth*0x10000/scaled_width`. A texel past `original` is 0. `None` for a shift that
    /// leaves no texel, which id's division by zero stops on.
    fn resampled(
        &self,
        original: &[u8],
        inwidth: usize,
        region: (usize, usize),
        table: &[u8; PALETTE_SIZE],
        mip: i32,
    ) -> Option<Image> {
        let shift = u32::try_from(mip).ok();
        let shrunk = |size: usize| shift.and_then(|s| size.checked_shr(s)).filter(|&n| n > 0);
        let (width, height) = (shrunk(PLAYER_TEXTURE.0)?, shrunk(PLAYER_TEXTURE.1)?);
        let fracstep = (region.0 << FRAC_BITS).checked_div(width)?;
        let mut rgba = Vec::with_capacity(
            width
                .saturating_mul(height)
                .saturating_mul(crate::RGBA_BYTES),
        );
        for i in 0..height {
            let row = i
                .saturating_mul(region.1)
                .checked_div(height)
                .unwrap_or(0)
                .saturating_mul(inwidth);
            let mut frac = fracstep >> 1;
            for _ in 0..width {
                let texel = original
                    .get(row.saturating_add(frac >> FRAC_BITS))
                    .copied()
                    .unwrap_or(0);
                rgba.extend(self.rgba(table.get(usize::from(texel)).copied().unwrap_or(texel)));
                frac = frac.saturating_add(fracstep);
            }
        }
        Some(Image {
            width: u32::try_from(width).ok()?,
            height: u32::try_from(height).ok()?,
            rgba,
        })
    }

    /// Each skin image, its 8-bit texels and each skin's four slots (REND-4.1, REND-4.2).
    fn skin_images(
        &self,
        bytes: &[u8],
        mdl: &Mdl<'_>,
        (width, height): (usize, usize),
        texels_of: SkinTexels,
    ) -> SkinImages {
        let size = width.saturating_mul(height);
        let filled = self.filled_colour();
        // A copy of the file from the first skin's type on: `Mod_FloodFillSkin` fills the
        // pixels after it, `skin`, before every skin it uploads.
        let mut data = bytes
            .get(mdl.format.header_size()..)
            .unwrap_or_default()
            .to_vec();
        let first = 4..4_usize.saturating_add(size);
        let mut images = Vec::new();
        let mut texels = Vec::new();
        let mut skins = Vec::new();
        let mut base = None;
        let mut at = 0_usize;
        let mut upload = |data: &mut Vec<u8>, from: usize| -> Option<usize> {
            if let Some(skin) = data.get_mut(first.clone()) {
                flood_fill_skin(skin, (width, height), filled);
            }
            let pixels = data.get(from..from.checked_add(size)?)?;
            texels.push(pixels.to_vec());
            images.push(Image {
                width: u32::try_from(width).ok()?,
                height: u32::try_from(height).ok()?,
                rgba: self.skin_rgba(pixels, width, texels_of),
            });
            Some(images.len().saturating_sub(1))
        };
        for _ in &mdl.skins {
            let Some(kind) = word(&data, at) else { break };
            let pixels = at.saturating_add(4);
            if kind == 0 {
                let image = upload(&mut data, pixels).unwrap_or(0);
                // QW-25.6: "save 8 bit texels for the player model to remap".
                base = Some(image);
                skins.push([image; SKIN_SLOTS]);
                at = pixels.saturating_add(size);
            } else {
                let count = word(&data, pixels).and_then(|n| usize::try_from(n).ok());
                let count = count.unwrap_or(0);
                let mut from = pixels
                    .saturating_add(4)
                    .saturating_add(count.saturating_mul(4));
                let mut slots = [None; SKIN_SLOTS];
                for j in 0..count {
                    if let Some(slot) = slots.get_mut(j & (SKIN_SLOTS - 1)) {
                        *slot = upload(&mut data, from);
                    }
                    from = from.saturating_add(size);
                }
                // "for (; j < 4; j++) gl_texturenum[i][j&3] = gl_texturenum[i][j - k]"
                for j in count..SKIN_SLOTS {
                    let earlier = j.checked_sub(count).and_then(|k| slots.get(k)).copied();
                    if let (Some(slot), Some(value)) = (slots.get_mut(j), earlier) {
                        *slot = value;
                    }
                }
                skins.push(slots.map(|s| s.unwrap_or(0)));
                at = from;
            }
        }
        SkinImages {
            images,
            texels,
            skins,
            base,
        }
    }
}

/// A model's skins as `Palette::skin_images` reads them.
struct SkinImages {
    images: Vec<Image>,
    texels: Vec<Vec<u8>>,
    skins: Vec<[usize; SKIN_SLOTS]>,
    /// The last single skin's image, `player_8bit_texels` for `progs/player.mdl`.
    base: Option<usize>,
}

/// `Mod_FloodFillSkin`: the background, the region of `skin`'s first pixel's colour joined to
/// it, filled with the colours at its edge so mipmapping draws no halo (REND-4.1).
fn flood_fill_skin(skin: &mut [u8], (width, _height): (usize, usize), filled: u8) {
    let Some(&fill) = skin.first() else { return };
    if fill == filled || fill == TRANSPARENT {
        return;
    }
    let mut fifo = vec![(0_usize, 0_usize); FLOODFILL_FIFO_SIZE];
    let mask = FLOODFILL_FIFO_SIZE - 1;
    let (mut inpt, mut outpt) = (1_usize, 0_usize);
    while outpt != inpt {
        let (x, y) = fifo.get(outpt).copied().unwrap_or_default();
        let mut fdc = filled;
        outpt = outpt.saturating_add(1) & mask;
        let mut step = |nx: usize, ny: usize, fdc: &mut u8| {
            let Some(at) = ny.checked_mul(width).and_then(|r| r.checked_add(nx)) else {
                return;
            };
            match skin.get(at).copied() {
                Some(p) if p == fill => {
                    if let Some(p) = skin.get_mut(at) {
                        *p = TRANSPARENT;
                    }
                    if let Some(entry) = fifo.get_mut(inpt) {
                        *entry = (nx, ny);
                    }
                    inpt = inpt.saturating_add(1) & mask;
                }
                Some(p) if p != TRANSPARENT => *fdc = p,
                _ => {}
            }
        };
        if let Some(left) = x.checked_sub(1) {
            step(left, y, &mut fdc);
        }
        if let Some(right) = x.checked_add(1).filter(|&r| r < width) {
            step(right, y, &mut fdc);
        }
        if let Some(up) = y.checked_sub(1) {
            step(x, up, &mut fdc);
        }
        // `y < skinheight - 1`: a row past the last is outside the skin, which `step` skips.
        step(x, y.saturating_add(1), &mut fdc);
        if let Some(p) = y
            .checked_mul(width)
            .and_then(|r| r.checked_add(x))
            .and_then(|at| skin.get_mut(at))
        {
            *p = fdc;
        }
    }
}

/// The little-endian int at `at`.
fn word(bytes: &[u8], at: usize) -> Option<i32> {
    let word = bytes.get(at..at.checked_add(4)?)?;
    Some(i32::from_le_bytes(<[u8; 4]>::try_from(word).ok()?))
}

/// C's `(int)` of a non-negative double, as an index; 0 for a negative or NaN value.
pub(crate) fn whole(value: f64) -> usize {
    usize::try_from(truncate(value)).unwrap_or(0)
}

/// C's float to int conversion, toward zero (REND-4.4, REND-4.8, REND-4.9).
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec REND-4.8: id converts the double to an int, which truncates toward zero"
)]
fn truncate(value: f64) -> i64 {
    value as i64
}

fn f32_of(value: usize) -> f32 {
    u16::try_from(value).map_or(f32::MAX, f32::from)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "spec REND-4.7: id converts the int light to a float"
)]
const fn f32_of_i32(value: i32) -> f32 {
    value as f32
}

/// uHexen2's `(mins[2] + maxs[2]) / 2` over `heights`: "`aliasmins[0] = ... = 32768;
/// aliasmaxs[0] = ... = -32768;`", each height taken in, then "`aliasmins[2] - 10`" and
/// "`aliasmaxs[2] + 10`" (H2-28.6).
pub(crate) fn uhexen2_middle(heights: impl Iterator<Item = f32>) -> f32 {
    let (mut low, mut high) = (UHEXEN2_BOUNDS_START, -UHEXEN2_BOUNDS_START);
    for z in heights {
        if low > z {
            low = z;
        }
        if high < z {
            high = z;
        }
    }
    ((low - UHEXEN2_BOUNDS_MARGIN) + (high + UHEXEN2_BOUNDS_MARGIN)) / 2.0
}

/// The bounds uHexen2 starts from before a model's vertices, "`32768`".
const UHEXEN2_BOUNDS_START: f32 = 32768.0;

#[cfg(test)]
pub(crate) mod tests;
