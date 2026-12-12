// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2007-2008 Kristian Duske
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/gl_draw.c, Draw_TextureMode_f
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_texmgr.c, TexMgr_TextureMode_f, TexMgr_Anisotropy_f, TexMgr_SetFilterModes
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_rmisc.c, GL_Overbright_f, GL_Fullbrights_f
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/r_alias.c, R_DrawAliasModel

//! How the surfaces are textured and lit, as the settings choose (REND-13.15 to REND-13.18):
//! `gl_fullbrights`, `gl_overbright`, `gl_overbright_models`, `gl_texturemode` and
//! `gl_texture_anisotropy`.

use crate::look::Look;
use egui_wgpu::wgpu;

/// `R_BuildLightMap`'s shift: 8 with `gl_overbright`, 7 without and in GLQuake (REND-13.19,
/// REND-5.4).
const OVERBRIGHT_SHIFT: u32 = 8;
const PLAIN_SHIFT: u32 = 7;
/// "`if (UseOverbright) result.rgb *= 2.0;`" (REND-13.19).
const OVERBRIGHT_SCALE: f32 = 2.0;
/// `gl_texturemode`'s registered text, QuakeSpasm's "`gl_texturemode.string =
/// glmodes[glmode_idx].name;`" with "`glmode_idx = NUM_GLMODES - 1; /* trilinear */`"
/// (REND-13.16).
pub const TEXTURE_MODE_DEFAULT: &str = "GL_LINEAR_MIPMAP_LINEAR";
/// The texture filter setting's name (REND-13.15 to REND-13.17).
pub const TEXTURE_MODE: &str = "gl_texturemode";
/// GLQuake's and uHexen2's refusal of a texture mode they do not name, "`Con_Printf ("bad
/// filter name\n");`".
const BAD_FILTER_NAME: &str = "bad filter name\n";
/// The anisotropic filtering setting's name (REND-13.15 to REND-13.17).
pub const ANISOTROPY: &str = "gl_texture_anisotropy";
const FULLBRIGHTS: &str = "gl_fullbrights";
const OVERBRIGHT: &str = "gl_overbright";
const OVERBRIGHT_MODELS: &str = "gl_overbright_models";
/// `atoi`'s base.
const DECIMAL: i64 = 10;
/// `gl_max_anisotropy`: the most wgpu takes, "`desc.anisotropy_clamp.min(16)`", and 1 on a
/// device without anisotropic filtering, which wgpu then sets itself (REND-13.17).
const MAX_ANISOTROPY: u16 = 16;
/// The text `TexMgr_Anisotropy_f` writes back below 1, "`Cvar_SetQuick
/// (&gl_texture_anisotropy, "1");`", and above the most, `Cvar_SetValueQuick`'s "`%i`" of it.
const ANISOTROPY_LOW_TEXT: &str = "1";
const ANISOTROPY_HIGH_TEXT: &str = "16";

/// Whether a texture's fullbright texels glow, `gl_fullbrights` (REND-13.24, REND-13.15).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fullbrights {
    /// "1": each glows over its lit texture, at full brightness.
    #[default]
    Glow,
    /// "0", and GLQuake: lit with the rest, the texture loaded whole.
    Lit,
}

/// How bright light may make a texture, `gl_overbright` (REND-13.19, REND-13.15).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overbright {
    /// "1": the lightmap shifted by 8 and doubled, up to twice the texture's colour.
    #[default]
    Doubled,
    /// "0", and GLQuake: shifted by 7, up to the texture's colour.
    Plain,
}

impl Overbright {
    /// How far `R_BuildLightMap` shifts a texel's sum (REND-13.19, REND-5.4).
    pub(crate) const fn light_shift(self) -> u32 {
        match self {
            Self::Doubled => OVERBRIGHT_SHIFT,
            Self::Plain => PLAIN_SHIFT,
        }
    }

    /// What the world's shader multiplies a lightmap texel by (REND-13.19), and the alias
    /// shader its lit skin (REND-13.21).
    pub(crate) const fn light_scale(self) -> f32 {
        match self {
            Self::Doubled => OVERBRIGHT_SCALE,
            Self::Plain => 1.0,
        }
    }
}

/// One of the six texture modes, QuakeSpasm's `glmodes` and GLQuake's `modes` (REND-13.16):
/// the magnification filter, the minification filter and how mip levels are taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextureMode {
    /// "`{GL_NEAREST, GL_NEAREST, "GL_NEAREST"}`"
    Nearest,
    /// "`{GL_NEAREST, GL_NEAREST_MIPMAP_NEAREST, "GL_NEAREST_MIPMAP_NEAREST"}`"
    NearestMipmapNearest,
    /// "`{GL_NEAREST, GL_NEAREST_MIPMAP_LINEAR, "GL_NEAREST_MIPMAP_LINEAR"}`"
    NearestMipmapLinear,
    /// "`{GL_LINEAR, GL_LINEAR, "GL_LINEAR"}`"
    Linear,
    /// "`{GL_LINEAR, GL_LINEAR_MIPMAP_NEAREST, "GL_LINEAR_MIPMAP_NEAREST"}`": GLQuake's
    /// "`gl_filter_min = GL_LINEAR_MIPMAP_NEAREST`".
    LinearMipmapNearest,
    /// "`{GL_LINEAR, GL_LINEAR_MIPMAP_LINEAR, "GL_LINEAR_MIPMAP_LINEAR"}`": QuakeSpasm's.
    #[default]
    LinearMipmapLinear,
}

/// What a change to `gl_texturemode` does (REND-13.16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModeChange {
    /// The mode is taken.
    Take(TextureMode),
    /// The setting is written again as the mode's own name, `Cvar_SetQuick (&gl_texturemode,
    /// glmodes[i].name)`, which takes it.
    Rename(&'static str),
    /// The text names no mode: the line printed, and the setting written back to the mode in
    /// use.
    Refuse {
        /// What the console prints.
        line: String,
        /// The mode in use's name.
        restore: &'static str,
    },
}

impl TextureMode {
    /// QuakeSpasm's `glmodes`, in its order, which a number picks from (REND-13.16).
    const ALL: [Self; 6] = [
        Self::Nearest,
        Self::NearestMipmapNearest,
        Self::NearestMipmapLinear,
        Self::Linear,
        Self::LinearMipmapNearest,
        Self::LinearMipmapLinear,
    ];

    /// The mode's name, as the setting holds it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Nearest => "GL_NEAREST",
            Self::NearestMipmapNearest => "GL_NEAREST_MIPMAP_NEAREST",
            Self::NearestMipmapLinear => "GL_NEAREST_MIPMAP_LINEAR",
            Self::Linear => "GL_LINEAR",
            Self::LinearMipmapNearest => "GL_LINEAR_MIPMAP_NEAREST",
            Self::LinearMipmapLinear => "GL_LINEAR_MIPMAP_LINEAR",
        }
    }

    /// The setting's text `text` changed to, with `self` in use, in `look` (REND-13.16):
    /// QuakeSpasm's `TexMgr_TextureMode_f` takes an exact name, renames a name in another case
    /// or a number from 1 to 6, and refuses the rest, writing the setting back; GLQuake's
    /// `Draw_TextureMode_f` takes a name in any case and refuses the rest; uHexen2's takes an
    /// exact name, renames a name in another case and refuses the rest, "`bad filter name`",
    /// writing the setting back (H2-28.2).
    #[must_use]
    pub fn change(self, text: &str, look: Look) -> ModeChange {
        let named = |test: &dyn Fn(&str) -> bool| Self::ALL.into_iter().find(|m| test(m.name()));
        match look {
            Look::QuakeSpasm => {
                if let Some(mode) = named(&|name| name == text) {
                    return ModeChange::Take(mode);
                }
                if let Some(mode) = named(&|name| name.eq_ignore_ascii_case(text)) {
                    return ModeChange::Rename(mode.name());
                }
                let numbered = usize::try_from(atoi(text).saturating_sub(1))
                    .ok()
                    .and_then(|index| Self::ALL.get(index));
                if let Some(mode) = numbered {
                    return ModeChange::Rename(mode.name());
                }
                ModeChange::Refuse {
                    line: format!("\"{text}\" is not a valid texturemode\n"),
                    restore: self.name(),
                }
            }
            Look::GlQuake => named(&|name| name.eq_ignore_ascii_case(text)).map_or_else(
                || ModeChange::Refuse {
                    line: BAD_FILTER_NAME.to_owned(),
                    restore: self.name(),
                },
                ModeChange::Take,
            ),
            Look::Hexen2 => {
                if let Some(mode) = named(&|name| name == text) {
                    return ModeChange::Take(mode);
                }
                named(&|name| name.eq_ignore_ascii_case(text)).map_or_else(
                    || ModeChange::Refuse {
                        line: BAD_FILTER_NAME.to_owned(),
                        restore: self.name(),
                    },
                    |mode| ModeChange::Rename(mode.name()),
                )
            }
        }
    }

    /// The magnification filter, `magfilter` (`maximize` in GLQuake).
    pub(crate) const fn magnify(self) -> wgpu::FilterMode {
        match self {
            Self::Nearest | Self::NearestMipmapNearest | Self::NearestMipmapLinear => {
                wgpu::FilterMode::Nearest
            }
            Self::Linear | Self::LinearMipmapNearest | Self::LinearMipmapLinear => {
                wgpu::FilterMode::Linear
            }
        }
    }

    /// The minification filter within a level, and the mip filter, `None` for a mode that
    /// takes the first level alone.
    pub(crate) const fn minify(self) -> (wgpu::FilterMode, Option<wgpu::MipmapFilterMode>) {
        use wgpu::{FilterMode, MipmapFilterMode};
        match self {
            Self::Nearest => (FilterMode::Nearest, None),
            Self::NearestMipmapNearest => (FilterMode::Nearest, Some(MipmapFilterMode::Nearest)),
            Self::NearestMipmapLinear => (FilterMode::Nearest, Some(MipmapFilterMode::Linear)),
            Self::Linear => (FilterMode::Linear, None),
            Self::LinearMipmapNearest => (FilterMode::Linear, Some(MipmapFilterMode::Nearest)),
            Self::LinearMipmapLinear => (FilterMode::Linear, Some(MipmapFilterMode::Linear)),
        }
    }
}

/// C's `atoi`: leading white space, a sign, then the digits up to the first that is not;
/// 0 when there are none.
fn atoi(text: &str) -> i64 {
    let text = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let (negative, digits) = match text.as_bytes().first() {
        Some(b'-') => (true, text.get(1..).unwrap_or("")),
        Some(b'+') => (false, text.get(1..).unwrap_or("")),
        _ => (false, text),
    };
    let mut value: i64 = 0;
    for digit in digits.bytes().take_while(u8::is_ascii_digit) {
        value = value
            .saturating_mul(DECIMAL)
            .saturating_add(i64::from(digit.wrapping_sub(b'0')));
    }
    if negative {
        value.saturating_neg()
    } else {
        value
    }
}

/// `gl_texture_anisotropy` as the samplers take it, 1 to 16 (REND-13.17).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anisotropy(u16);

impl Default for Anisotropy {
    fn default() -> Self {
        Self(1)
    }
}

/// What `TexMgr_Anisotropy_f` does with the setting's value (REND-13.17).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnisotropyChange {
    /// The value is taken.
    Take(Anisotropy),
    /// The setting is written as this text, which is then taken.
    Write(&'static str),
}

impl Anisotropy {
    /// The setting's `value` (REND-13.17): below 1 it is written "1", above the most the most,
    /// and else taken, its fraction dropped as the sampler's whole number has none.
    #[must_use]
    pub fn change(value: f32) -> AnisotropyChange {
        if value < 1.0 {
            AnisotropyChange::Write(ANISOTROPY_LOW_TEXT)
        } else if value > f32::from(MAX_ANISOTROPY) {
            AnisotropyChange::Write(ANISOTROPY_HIGH_TEXT)
        } else {
            let whole = (1..=MAX_ANISOTROPY)
                .rev()
                .find(|&n| f32::from(n) <= value)
                .unwrap_or(1);
            AnisotropyChange::Take(Self(whole))
        }
    }

    /// The sampler's `anisotropy_clamp`.
    pub(crate) const fn clamp(self) -> u16 {
        self.0
    }
}

/// How the surfaces are textured and lit (REND-13.15 to REND-13.17).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Surfaces {
    /// `gl_fullbrights`.
    pub fullbrights: Fullbrights,
    /// `gl_overbright`.
    pub overbright: Overbright,
    /// `gl_overbright_models` (REND-13.21).
    pub models: Overbright,
    /// `gl_texturemode`.
    pub mode: TextureMode,
    /// `gl_texture_anisotropy`.
    pub anisotropy: Anisotropy,
}

impl Look {
    /// The surfaces as the look ships them: QuakeSpasm's `gl_fullbrights` "1",
    /// `gl_overbright` "1", `gl_overbright_models` "1", trilinear filtering and
    /// `gl_texture_anisotropy` "1"; GLQuake's none of them and `GL_LINEAR_MIPMAP_NEAREST`
    /// (REND-13.1, REND-3.3, REND-13.21); uHexen2's `GL_LINEAR_MIPMAP_NEAREST`, "`int
    /// gl_filter_idx = 4; /* Bilinear */`", and `gl_texture_anisotropy` "1", no fullbright
    /// texels and its lightmaps not doubled (H2-28.2).
    #[must_use]
    pub const fn surfaces(self) -> Surfaces {
        match self {
            Self::QuakeSpasm => Surfaces {
                fullbrights: Fullbrights::Glow,
                overbright: Overbright::Doubled,
                models: Overbright::Doubled,
                mode: TextureMode::LinearMipmapLinear,
                anisotropy: Anisotropy(1),
            },
            Self::GlQuake | Self::Hexen2 => Surfaces {
                fullbrights: Fullbrights::Lit,
                overbright: Overbright::Plain,
                models: Overbright::Plain,
                mode: TextureMode::LinearMipmapNearest,
                anisotropy: Anisotropy(1),
            },
        }
    }
}

/// What reading the settings asks of the host (REND-13.16, REND-13.17).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SurfaceEffect {
    /// A line for the console.
    Print(String),
    /// A setting written, `Cvar_SetQuick`.
    Set {
        /// The setting's name.
        name: &'static str,
        /// Its new text.
        text: &'static str,
    },
}

/// The texture mode in use and the setting's text it was last read from, as `gl_texturemode`'s
/// callback acts on a change only (REND-13.16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfaceSettings {
    mode: TextureMode,
    seen: String,
}

impl SurfaceSettings {
    /// The look's shipped mode, the setting's registered text taken as read: in GLQuake's look
    /// that text stands for `GL_LINEAR_MIPMAP_NEAREST` until it changes (REND-13.16).
    #[must_use]
    pub fn new(look: Look) -> Self {
        Self {
            mode: look.surfaces().mode,
            seen: TEXTURE_MODE_DEFAULT.to_owned(),
        }
    }

    /// The surfaces the settings give in `look`, `text` the setting `gl_texturemode`'s and
    /// `value` each setting's by name, and what the host must print and set (REND-13.15 to
    /// REND-13.17, REND-13.21). GLQuake's look has no `gl_fullbrights`, `gl_overbright`,
    /// `gl_overbright_models` nor `gl_texture_anisotropy`; uHexen2's has the last alone, read
    /// as QuakeSpasm's is, "`if (var->value < 1) Cvar_SetQuick (var, "1");`" (H2-28.2).
    pub fn read(
        &mut self,
        look: Look,
        text: Option<&str>,
        value: impl Fn(&str) -> Option<f32>,
    ) -> (Surfaces, Vec<SurfaceEffect>) {
        let mut effects = Vec::new();
        if let Some(text) = text.filter(|&text| text != self.seen) {
            text.clone_into(&mut self.seen);
            match self.mode.change(text, look) {
                ModeChange::Take(mode) => self.mode = mode,
                ModeChange::Rename(name) => effects.push(SurfaceEffect::Set {
                    name: TEXTURE_MODE,
                    text: name,
                }),
                ModeChange::Refuse { line, restore } => {
                    effects.push(SurfaceEffect::Print(line));
                    effects.push(SurfaceEffect::Set {
                        name: TEXTURE_MODE,
                        text: restore,
                    });
                }
            }
        }
        let mut surfaces = look.surfaces();
        surfaces.mode = self.mode;
        match look {
            Look::QuakeSpasm => {
                let on = |name: &str| value(name).is_none_or(|v| v != 0.0);
                if !on(FULLBRIGHTS) {
                    surfaces.fullbrights = Fullbrights::Lit;
                }
                if !on(OVERBRIGHT) {
                    surfaces.overbright = Overbright::Plain;
                }
                if !on(OVERBRIGHT_MODELS) {
                    surfaces.models = Overbright::Plain;
                }
            }
            Look::GlQuake | Look::Hexen2 => {}
        }
        match look {
            Look::QuakeSpasm | Look::Hexen2 => {
                match Anisotropy::change(value(ANISOTROPY).unwrap_or(1.0)) {
                    AnisotropyChange::Take(anisotropy) => surfaces.anisotropy = anisotropy,
                    AnisotropyChange::Write(text) => effects.push(SurfaceEffect::Set {
                        name: ANISOTROPY,
                        text,
                    }),
                }
            }
            Look::GlQuake => {}
        }
        (surfaces, effects)
    }
}

#[cfg(test)]
mod tests;
