// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2005-2012 O.Sezer <sezero@users.sourceforge.net>
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/gl_rmain.c, R_DrawAliasModel, GL_DrawAliasFrame, R_DrawViewModel, R_DrawSpriteModel
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/gl_vidsdl.c, VID_InitPalette
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/gl_rmisc.c, R_TranslatePlayerSkin

//! Hexen II's entity looks as its GL build draws them (H2-22): the model light styles and
//! absolute light, the rotating items' light and float, the scale along chosen axes from a
//! chosen origin, the colour shade, the translucency and the players' class colours.

use qs_client::DrawLooks;

use qs_client::ClassSkin;

use crate::alias::{
    BOTTOM_COLOR_MASK, COLOR_ROW_SHIFT, PALETTE_SIZE, TOP_COLOR_MASK, normalize, rotate_for_entity,
};
use crate::mesh::Palette;
use crate::vector::sub;
use crate::{AXES, RGBA_BYTES};

/// `MLS_MASKIN`, `MLS_NONE` and `MLS_ABSLIGHT`: the draw flags' model light style.
const MLS_MASKIN: i32 = 7;
const MLS_NONE: i32 = 0;
const MLS_ABSLIGHT: i32 = 7;
/// "`d_lightstylevalue[24+mls]/2`": the styles 25 to 30 light the model at half.
const MLS_STYLE_BASE: i32 = 24;
const MLS_STYLE_SHARE: i32 = 2;
/// `SCALE_TYPE_MASKIN` and its three: X, Y and Z; X and Y; Z.
const SCALE_TYPE_MASKIN: i32 = 24;
const SCALE_TYPE_UNIFORM: i32 = 0;
const SCALE_TYPE_XYONLY: i32 = 8;
const SCALE_TYPE_ZONLY: i32 = 16;
/// `SCALE_ORIGIN_MASKIN` and its three: the centre, the bottom and the top.
const SCALE_ORIGIN_MASKIN: i32 = 96;
const SCALE_ORIGIN_CENTER: i32 = 0;
const SCALE_ORIGIN_BOTTOM: i32 = 32;
const SCALE_ORIGIN_TOP: i32 = 64;
/// `DRF_TRANSLUCENT`.
const DRF_TRANSLUCENT: i32 = 128;
/// "`intensity = (float)e->abslight / 255.0f`": a brush entity's full absolute light.
const ABSLIGHT_FULL: f32 = 255.0;
/// "`if (e->scale != 0 && e->scale != 100)`", "`(float)e->scale / 100.0f`".
const FULL_SCALE: i32 = 100;
const SCALE_PERCENT: f32 = 100.0;
/// "`(entScale-1.0)*127.95`": the shift of the scaled model's origin, in vertex steps.
const SCALE_SHIFT: f64 = 127.95;
/// The top origin's "`zfact*2.0`".
const TOP_SHIFT: f64 = 2.0;
/// `EF_ROTATE`'s light, "`60 + 34 + sin(e->origin[0] + e->origin[1] + (cl.time*3.8)) * 34`",
/// and its float, "`sin(e->origin[0] + e->origin[1] + (cl.time*3)) * 5.5`".
const ROTATE_LIGHT: f64 = 60.0 + 34.0;
const ROTATE_SWING: f64 = 34.0;
const ROTATE_LIGHT_RATE: f64 = 3.8;
const FLOAT_RATE: f64 = 3.0;
const FLOAT_HEIGHT: f64 = 5.5;

/// `EF_TRANSPARENT`, `EF_HOLEY` and `EF_SPECIAL_TRANS`: the model flags that choose how
/// Hexen II uploads a model's skins (H2-22.7).
const EF_TRANSPARENT: i32 = 1 << 12;
const EF_HOLEY: i32 = 1 << 14;
const EF_SPECIAL_TRANS: i32 = 1 << 15;
/// `EF_FACE_VIEW`: "Poly Model always faces you" (H2-22.8).
const EF_FACE_VIEW: i32 = 1 << 16;
/// `R_RotateForEntity2`'s pitch straight up and straight down, "`pitch = 90`" and
/// "`pitch = 270`", and the turn "`if (yaw < 0) yaw += 360`".
const STRAIGHT_UP: f32 = 90.0;
const STRAIGHT_DOWN: f32 = 270.0;
const FULL_TURN_DEGREES: f32 = 360.0;
/// The palette index `GL_Upload8` makes transparent, "`if (p == 255)`".
const TRANSPARENT_INDEX: u8 = 255;
/// The index `TEX_TRANSPARENT` and `TEX_HOLEY` cut, "`if (p == 0)`".
const HOLE_INDEX: u8 = 0;
/// "`trans[i] |= MASK_a`" and "`p = (int)(255 * r_wateralpha.value) & 0xff`".
const FULL_ALPHA: u8 = 255;
const ALPHA_SCALE: f32 = 255.0;

/// `color_offsets`: each class's first row in `gfx/player.lmp` after the first, in bytes
/// (H2-22.9).
const CLASS_COLOR_OFFSETS: [usize; 5] = [2 * 14 * 256, 0, 14 * 256, 2 * 14 * 256, 2 * 14 * 256];
/// "`if (top > 10) top = 0;`": the colours a class's rows hold (H2-22.9).
const CLASS_COLORS: usize = 10;
/// The rows of a class in `gfx/player.lmp` before its colours' rows: "`colorA = playerTranslation
/// + 256 + ...`", "`colorB = colorA + 256`" and "`sourceA = colorB + 256 + ...`" (H2-22.9).
const SHIRT_ROW: usize = 1;
const TROUSERS_ROW: usize = 2;
const FIRST_COLOR_ROW: usize = 3;
/// "`*colorA != 255`": the index a class's row leaves untranslated (H2-22.9).
const UNTRANSLATED: u8 = 255;

/// Hexen II's `playerTranslation`, `gfx/player.lmp`: for each class, which of its skin's
/// indices the shirt and the trousers take and the colours they take (H2-22.9).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ClassColors(Vec<u8>);

/// What a Hexen II player's translated skin is made from (H2-22.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClassKey {
    /// The slot's class and which class's texels it draws.
    pub skin: ClassSkin,
    /// `gl_playermip.integer`.
    pub mip: i32,
}

/// Which game's models are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModelGame {
    /// Quake's.
    #[default]
    Quake,
    /// Hexen II's (H2-22.7).
    Hexen2,
}

/// How an alias entity is turned (H2-22.8).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Turn {
    /// Quake's `R_RotateForEntity`: roll about x, `-angles[0]` about y, yaw about z (REND-4.5).
    #[default]
    Quake,
    /// Hexen II's `R_RotateForEntity2`: as Quake's but "`glRotatef_fp (-e->angles[2], 1, 0,
    /// 0)`", the roll the other way.
    Hexen2,
    /// `EF_FACE_VIEW`: "`glRotatef_fp (-angles[0], 0, 1, 0)`" with the pitch toward the eye,
    /// then "`glRotatef_fp (angles[1], 0, 0, 1)`" with the yaw toward it, then the entity's
    /// roll the other way.
    FacingView {
        /// The pitch toward the eye, in whole degrees from 0 to 360.
        pitch: f32,
        /// The yaw toward the eye, in whole degrees from 0 to 360.
        yaw: f32,
    },
}

/// Whether an alias model faces the eye, `EF_FACE_VIEW` (H2-22.8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Facing {
    /// It turns as its entity is turned.
    #[default]
    Entity,
    /// It faces the eye.
    View,
}

/// Which game's rules a model's skins are uploaded by.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum SkinUpload {
    /// Quake's: every texel opaque.
    #[default]
    Quake,
    /// Hexen II's, by the model's flags (H2-22.7), `r_wateralpha` as it is at the load.
    Hexen2 {
        /// `r_wateralpha`.
        water_alpha: f32,
    },
}

/// How an alias model's triangles are blended in the alpha pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SkinBlend {
    /// QuakeSpasm's: by the entity's alpha, writing no depth (REND-14.2).
    #[default]
    Entity,
    /// Hexen II's: by the skin's alpha times the entity's, writing depth (H2-22.7).
    Texture,
    /// Hexen II's `EF_SPECIAL_TRANS`: "`glBlendFunc_fp (GL_ONE_MINUS_SRC_ALPHA,
    /// GL_SRC_ALPHA)`" by the skin's alpha, unculled, writing depth (H2-22.7).
    Inverted,
}

/// How `GL_Upload8` turns a Hexen II model's 8-bit skin into colours, by its flags (H2-22.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SkinTexels {
    /// Every texel opaque in its palette colour.
    Plain,
    /// `TEX_TRANSPARENT`: 0 clear, an odd index at the water alpha, an even one opaque.
    Transparent {
        /// "`(int)(255 * r_wateralpha.value) & 0xff`".
        odd: u8,
    },
    /// `TEX_HOLEY`: 0 and 255 clear.
    Holey,
    /// `TEX_SPECIAL_TRANS`: through the particles' translucency table.
    SpecialTrans,
    /// `TEX_ALPHA`, a picture's: 255 clear in a neighbour's colour (H2-22.10).
    Alpha,
}

impl Turn {
    /// `position`, a vertex of the model in its own space, turned and moved to `origin` by
    /// the entity's `angles`.
    pub(crate) fn place(
        self,
        origin: [f32; AXES],
        [pitch, yaw, roll]: [f32; AXES],
        position: [f32; AXES],
    ) -> [f32; AXES] {
        match self {
            Self::Quake => rotate_for_entity(origin, [-pitch, yaw, roll], position),
            Self::Hexen2 => rotate_for_entity(origin, [-pitch, yaw, -roll], position),
            Self::FacingView { pitch, yaw } => {
                // GL applies the last `glRotatef` first: the roll, then the yaw, then the
                // pitch.
                let rolled = rotate_for_entity([0.0; AXES], [0.0, 0.0, -roll], position);
                let turned = rotate_for_entity([0.0; AXES], [0.0, yaw, 0.0], rolled);
                rotate_for_entity(origin, [-pitch, 0.0, 0.0], turned)
            }
        }
    }

    /// `R_RotateForEntity2`'s `EF_FACE_VIEW` angles of an entity at `origin` seen from `eye`
    /// (H2-22.8): the direction to the eye normalized; straight up or down "`if (angles[1] ==
    /// 0 && angles[0] == 0)`", else "`(int) (atan2(angles[1], angles[0]) * 180 / M_PI)`" and
    /// "`(int) (atan2(angles[2], forward) * 180 / M_PI)`", each below 0 taken round once.
    pub(crate) fn facing(eye: [f32; AXES], origin: [f32; AXES]) -> Self {
        let [x, y, z] = normalize(sub(eye, origin));
        // "`if (angles[1] == 0 && angles[0] == 0)`", exactly.
        if y == 0.0 && x == 0.0 {
            let pitch = if z > 0.0 { STRAIGHT_UP } else { STRAIGHT_DOWN };
            return Self::FacingView { pitch, yaw: 0.0 };
        }
        let whole = |radians: f64| {
            let degrees = whole_degrees(radians.to_degrees());
            if degrees < 0.0 {
                degrees + FULL_TURN_DEGREES
            } else {
                degrees
            }
        };
        let yaw = whole(f64::from(y).atan2(f64::from(x)));
        let forward = f64::from(x * x + y * y).sqrt();
        let pitch = whole(f64::from(z).atan2(forward));
        Self::FacingView { pitch, yaw }
    }
}

impl SkinUpload {
    /// How a model of `flags` has its skins uploaded: `Mod_LoadAllSkins`' "`if (mdl_flags &
    /// EF_TRANSPARENT) ... else if (mdl_flags & EF_HOLEY) ... else if (mdl_flags &
    /// EF_SPECIAL_TRANS)`" in Hexen II; plain in Quake.
    pub(crate) fn texels(self, flags: i32) -> SkinTexels {
        let Self::Hexen2 { water_alpha } = self else {
            return SkinTexels::Plain;
        };
        if flags & EF_TRANSPARENT != 0 {
            SkinTexels::Transparent {
                odd: low_byte(ALPHA_SCALE * water_alpha),
            }
        } else if flags & EF_HOLEY != 0 {
            SkinTexels::Holey
        } else if flags & EF_SPECIAL_TRANS != 0 {
            SkinTexels::SpecialTrans
        } else {
            SkinTexels::Plain
        }
    }

    /// Whether a model of `flags` faces the eye: `EF_FACE_VIEW` in Hexen II (H2-22.8).
    pub(crate) const fn facing(self, flags: i32) -> Facing {
        match self {
            Self::Hexen2 { .. } if flags & EF_FACE_VIEW != 0 => Facing::View,
            Self::Quake | Self::Hexen2 { .. } => Facing::Entity,
        }
    }

    /// The glow of the model named `name`: Hexen II's `Mod_SetAliasModelExtraFlags`
    /// (H2-22.11).
    pub(crate) fn glow(self, name: &str) -> Option<Glow> {
        match self {
            Self::Quake => None,
            Self::Hexen2 { .. } => Glow::of(name),
        }
    }
}

impl SkinTexels {
    /// How the model's triangles are blended: by their skin's alpha but for a plain one.
    pub(crate) const fn blend(self) -> SkinBlend {
        match self {
            Self::Plain | Self::Alpha => SkinBlend::Entity,
            Self::Transparent { .. } | Self::Holey => SkinBlend::Texture,
            Self::SpecialTrans => SkinBlend::Inverted,
        }
    }
}

/// Whether a model has `EF_ROTATE`, which Hexen II lights and floats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rotates {
    Yes,
    No,
}

/// How an alias model's vertices are stretched in the model, `R_DrawAliasModel`'s `tmatrix`
/// beside the model's own scale and origin (H2-22.3): each axis times `factor`, less `shift`
/// of the model's scale, then `lift` up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    /// Each axis's `entScale`, or 1.
    pub factor: [f32; AXES],
    /// `xyfact`, `xyfact` and `zfact`, each 0 where the origin keeps that axis.
    pub shift: [f32; AXES],
    /// `EF_ROTATE`'s float.
    pub lift: f32,
}

impl Stretch {
    /// The model as it is.
    pub const NONE: Self = Self {
        factor: [1.0; AXES],
        shift: [0.0; AXES],
        lift: 0.0,
    };

    /// `position`, a vertex of a model of `scale` and `scale_origin`, stretched.
    #[must_use]
    pub fn apply(
        &self,
        position: [f32; AXES],
        scale: [f32; AXES],
        scale_origin: [f32; AXES],
    ) -> [f32; AXES] {
        let mut out = [0.0; AXES];
        for (axis, o) in out.iter_mut().enumerate() {
            let (Some(p), Some(s), Some(so), Some(k), Some(f)) = (
                position.get(axis),
                scale.get(axis),
                scale_origin.get(axis),
                self.factor.get(axis),
                self.shift.get(axis),
            ) else {
                continue;
            };
            *o = (p - so) * k + so - s * f;
        }
        out[2] += self.lift;
        out
    }
}

/// An entity's Hexen II looks, as the renderer reads them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Looks(pub(crate) DrawLooks);

impl Looks {
    /// `R_DrawAliasModel`'s light when it is not the light at the entity (H2-22.1): an
    /// `EF_ROTATE` model's swing, `MLS_ABSLIGHT`'s `abslight`, another model light style's
    /// half of style `24 + mls`; `None` for `MLS_NONE`.
    pub(crate) fn light(
        self,
        rotates: Rotates,
        (origin, time): ([f32; AXES], f32),
        style: impl Fn(u8) -> i32,
    ) -> Option<f32> {
        let mls = self.0.drawflags & MLS_MASKIN;
        if rotates == Rotates::Yes {
            let phase = f64::from(origin[0] + origin[1]) + f64::from(time) * ROTATE_LIGHT_RATE;
            return Some(narrow(ROTATE_LIGHT + phase.sin() * ROTATE_SWING));
        }
        match mls {
            MLS_NONE => None,
            MLS_ABSLIGHT => Some(widen(self.0.abslight)),
            _ => {
                let index = u8::try_from(MLS_STYLE_BASE.saturating_add(mls)).unwrap_or(0);
                Some(widen(
                    style(index).checked_div(MLS_STYLE_SHARE).unwrap_or(0),
                ))
            }
        }
    }

    /// `R_DrawAliasModel`'s `tmatrix` (H2-22.3): a scale other than 0 and 100 stretches the
    /// axes its type names and moves the origin its origin type names; an `EF_ROTATE` model
    /// floats. A type or origin of none of the three keeps the model as it is.
    pub(crate) fn stretch(self, rotates: Rotates, (origin, time): ([f32; AXES], f32)) -> Stretch {
        let mut stretch = Stretch::NONE;
        let scale = self.0.scale;
        if scale != 0 && scale != FULL_SCALE {
            let ent_scale = widen(scale) / SCALE_PERCENT;
            let fact = narrow((f64::from(ent_scale) - 1.0) * SCALE_SHIFT);
            let (axes, xy, z) = match self.0.drawflags & SCALE_TYPE_MASKIN {
                SCALE_TYPE_UNIFORM => ([ent_scale; AXES], fact, fact),
                SCALE_TYPE_XYONLY => ([ent_scale, ent_scale, 1.0], fact, 1.0),
                SCALE_TYPE_ZONLY => ([1.0, 1.0, ent_scale], 1.0, fact),
                _ => return stretch,
            };
            stretch.factor = axes;
            stretch.shift = match self.0.drawflags & SCALE_ORIGIN_MASKIN {
                SCALE_ORIGIN_CENTER => [xy, xy, z],
                SCALE_ORIGIN_BOTTOM => [xy, xy, 0.0],
                SCALE_ORIGIN_TOP => [xy, xy, narrow(f64::from(z) * TOP_SHIFT)],
                _ => return Stretch::NONE,
            };
        }
        if rotates == Rotates::Yes {
            let phase = f64::from(origin[0] + origin[1]) + f64::from(time) * FLOAT_RATE;
            stretch.lift = narrow(phase.sin() * FLOAT_HEIGHT);
        }
        stretch
    }

    /// A brush entity's light in place of its lightmaps (H2-22.6): `MLS_ABSLIGHT`'s
    /// "`(float)e->abslight / 255.0f`", else 1 for a `DRF_TRANSLUCENT` one; `None` for the
    /// lightmaps.
    pub(crate) fn brush_light(self) -> Option<f32> {
        if self.0.drawflags & MLS_MASKIN == MLS_ABSLIGHT {
            Some(widen(self.0.abslight) / ABSLIGHT_FULL)
        } else if self.0.drawflags & DRF_TRANSLUCENT != 0 {
            Some(1.0)
        } else {
            None
        }
    }

    /// A brush entity's alpha (H2-22.6): `r_wateralpha` for a `DRF_TRANSLUCENT` one, else
    /// none of its own.
    pub(crate) fn brush_alpha(self, water_alpha: f32) -> Option<f32> {
        (self.0.drawflags & DRF_TRANSLUCENT != 0).then_some(water_alpha)
    }

    /// The alpha of a `DRF_TRANSLUCENT` entity, `r_wateralpha`, else 1 (H2-22.4).
    pub(crate) fn alpha(self, water_alpha: f32) -> f32 {
        if self.0.drawflags & DRF_TRANSLUCENT == 0 {
            1.0
        } else {
            water_alpha
        }
    }
}

impl ClassColors {
    /// The table read from `gfx/player.lmp`'s bytes.
    #[must_use]
    pub(crate) const fn new(lmp: Vec<u8>) -> Self {
        Self(lmp)
    }

    /// `R_TranslatePlayerSkin`'s `translate` for `class` in `colors` (H2-22.9): every index
    /// itself, but where the class's shirt row is not 255 its chosen colour's row, then where
    /// its trousers row is not 255 theirs, a colour over 10 or 0 none. `None` for a class
    /// outside `color_offsets` or a row past the file's end, which C reads past its array.
    pub(crate) fn table(&self, class: u8, colors: i32) -> Option<[u8; PALETTE_SIZE]> {
        let offset = *CLASS_COLOR_OFFSETS.get(usize::from(class).checked_sub(1)?)?;
        let row = |n: usize| {
            let start = PALETTE_SIZE.checked_mul(n)?.checked_add(offset)?;
            self.0.get(start..start.checked_add(PALETTE_SIZE)?)
        };
        // "`top -= 1`" after "`if (top > 10) top = 0;`": a colour from 1 to 10 names a row.
        let chosen = |color: i32| {
            let color = usize::try_from(color).ok()?;
            (1..=CLASS_COLORS)
                .contains(&color)
                .then_some(color)?
                .checked_sub(1)
        };
        let colored = |marks: usize, color: Option<usize>| match color {
            Some(color) => Some(Some((
                row(marks)?,
                row(FIRST_COLOR_ROW.checked_add(color)?)?,
            ))),
            None => Some(None),
        };
        let shirt = colored(
            SHIRT_ROW,
            chosen((colors & TOP_COLOR_MASK) >> COLOR_ROW_SHIFT),
        )?;
        let trousers = colored(TROUSERS_ROW, chosen(colors & BOTTOM_COLOR_MASK))?;
        let mut table = [0_u8; PALETTE_SIZE];
        for (i, entry) in (0..=u8::MAX).zip(table.iter_mut()) {
            *entry = i;
            for (marks, source) in shirt.iter().chain(&trousers) {
                let i = usize::from(i);
                if marks.get(i).is_some_and(|&m| m != UNTRANSLATED) {
                    *entry = source.get(i).copied().unwrap_or(*entry);
                }
            }
        }
        Some(table)
    }
}

impl Palette {
    /// `RTint`, `GTint` and `BTint` of `colorshade` (H2-22.2): the colour of
    /// `ColorIndex[shade / 16]` over the alpha `ColorPercent[15 - shade % 16]`; white for 0.
    pub(crate) fn tint(&self, colorshade: u8) -> [f32; AXES] {
        if colorshade == 0 {
            return [1.0; AXES];
        }
        let [r, g, b, alpha] = self.translucent(colorshade);
        let over = f32::from(alpha);
        [
            f32::from(r) / over,
            f32::from(g) / over,
            f32::from(b) / over,
        ]
    }

    /// `GL_Upload8`'s colours of a skin's 8-bit `pixels`, `width` wide, uploaded as `texels`
    /// says (H2-22.7): index 255 takes the colour of the first of the texels above, below,
    /// left and right of it that is not 255, or of index 0, and its alpha is 0; then each mode
    /// sets the alpha, or the colour and alpha, of its own.
    pub(crate) fn skin_rgba(&self, pixels: &[u8], width: usize, texels: SkinTexels) -> Vec<u8> {
        if texels == SkinTexels::Plain {
            return pixels.iter().flat_map(|&p| self.rgba(p)).collect();
        }
        let size = pixels.len();
        let at = |i: Option<usize>| i.and_then(|i| pixels.get(i)).copied();
        let mut out = Vec::with_capacity(size.saturating_mul(RGBA_BYTES));
        for (i, &p) in pixels.iter().enumerate() {
            let [mut r, mut g, mut b, _] = self.rgba(p);
            let mut alpha = FULL_ALPHA;
            if p == TRANSPARENT_INDEX {
                let opaque = |n: Option<usize>| at(n).filter(|&q| q != TRANSPARENT_INDEX);
                let above = (i > width).then(|| i.checked_sub(width)).flatten();
                let below = (i < size.saturating_sub(width)).then(|| i.checked_add(width));
                let left = (i > 0).then(|| i.checked_sub(1)).flatten();
                let right = (i < size.saturating_sub(1)).then(|| i.checked_add(1));
                let near = opaque(above)
                    .or_else(|| opaque(below.flatten()))
                    .or_else(|| opaque(left))
                    .or_else(|| opaque(right.flatten()))
                    .unwrap_or(HOLE_INDEX);
                [r, g, b, _] = self.rgba(near);
                alpha = 0;
            }
            match texels {
                SkinTexels::Plain | SkinTexels::Alpha => {}
                SkinTexels::Transparent { odd } => {
                    alpha = if p == HOLE_INDEX {
                        0
                    } else if p & 1 != 0 {
                        odd
                    } else {
                        FULL_ALPHA
                    };
                }
                SkinTexels::Holey => {
                    if p == HOLE_INDEX {
                        alpha = 0;
                    }
                }
                SkinTexels::SpecialTrans => [r, g, b, alpha] = self.special_trans(p),
            }
            out.extend([r, g, b, alpha]);
        }
        out
    }
}

mod glow;

pub(crate) use glow::{Glow, GlowAt};
pub use glow::{GlowSetting, GlowVertex, Glows};

#[cfg(test)]
mod tests;

/// C's `(int)` of a `double` of whole degrees, toward zero, kept in a `float`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec H2-22.8: (int) truncates the degrees toward zero, then the float holds them"
)]
fn whole_degrees(degrees: f64) -> f32 {
    degrees.trunc() as f32
}

/// C's "`(int)(value) & 0xff`": toward zero, then its low byte.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec H2-22.7: (int) truncates toward zero, then & 0xff keeps the low byte"
)]
fn low_byte(value: f32) -> u8 {
    (value as i32).to_le_bytes()[0]
}

/// C's assignment of a `double` to a `float`, to nearest.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec H2-22.1: the double light and stretch are kept in floats"
)]
fn narrow(value: f64) -> f32 {
    value as f32
}

/// C's `int` in a `float`.
#[expect(
    clippy::cast_precision_loss,
    reason = "spec H2-22.1: abslight, a style's half and a scale, each far below 2^24"
)]
const fn widen(value: i32) -> f32 {
    value as f32
}
