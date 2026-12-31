// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2007-2008 Kristian Duske
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_screen.c, AdaptFovx, SCR_CalcRefdef, SCR_Conwidth_f
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_draw.c, GL_SetCanvas, Draw_ConsoleBackground
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_texmgr.c, TexMgr_LoadImage8
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/gl_draw.c, Draw_ConsoleBackground
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/gl_vidsdl.c, VID_ConWidth

//! Which engine's look a frame takes (REND-13): QuakeSpasm's by default, GLQuake's as a mode a
//! caller chooses, as ADR-0012 keeps the loaders' modes, and uHexen2's GL build's, Hexen II's
//! (H2-28).

use std::borrow::Cow;

use crate::FULL_TURN;
use crate::mesh::GAMMA;
use qs_bytes::crc::crc_block;
use qs_client::{BarLayout, ConsoleHold, Layout, VIEWSIZE_NO_BAR, ViewSize};

/// The name `TexMgr_LoadImage8` looks for: "`strstr(glt->name, "shot1sid")`" (REND-13.27).
const SHOT1SID: &[u8] = b"shot1sid";
/// Its size, "`glt->width == 32 && glt->height == 32`".
const SHOT1SID_SIZE: (u32, u32) = (32, 32);
/// The pixels its CRC covers, "`CRC_Block(data, 1024)`", all of them.
const SHOT1SID_BYTES: usize = 1024;
/// The CRC, "`== 65393`".
const SHOT1SID_CRC: u16 = 65393;
/// The row it copies, "`memcpy (data, data + 32*31, 32)`".
const SHOT1SID_ROW: usize = 32;

/// `Draw_FadeScreen`'s alpha: QuakeSpasm's "`glColor4f (0, 0, 0, 0.5)`" and GLQuake's 0.8
/// (REND-13.7).
const QUAKESPASM_FADE: f32 = 0.5;
const GLQUAKE_FADE: f32 = 0.8;
/// QuakeSpasm's screen settings' defaults (REND-13.10): "`{"scr_menuscale", "1",
/// CVAR_ARCHIVE}`", `scr_sbarscale` "1", `scr_sbaralpha` "0.75", `scr_conwidth` "0",
/// `scr_conscale` "1", `scr_crosshairscale` "1", `scr_conalpha` "0.5" and `fov_adapt` "1".
const SCR_MENUSCALE: f32 = 1.0;
const SCR_SBARSCALE: f32 = 1.0;
const SCR_SBARALPHA: f32 = 0.75;
const SCR_CONWIDTH: f32 = 0.0;
const SCR_CONSCALE: f32 = 1.0;
const SCR_CROSSHAIRSCALE: f32 = 1.0;
const SCR_CONALPHA: f32 = 0.5;
/// `GL_SetCanvas`'s menu canvas, 320 by 200 (REND-13.10).
const MENU_SIZE: [f32; 2] = [320.0, 200.0];
/// The bar's canvas, 320 wide and 48 high (REND-13.10).
const BAR_SIZE: [f32; 2] = [320.0, 48.0];
/// "`s = CLAMP (1.0f, scr_crosshairscale.value, 10.0f);`"
const CROSSHAIR_SCALE_MAX: f32 = 10.0;
/// `SCR_Conwidth_f`'s "`vid.conwidth = CLAMP (320, vid.conwidth, vid.width); vid.conwidth &=
/// 0xFFFFFFF8;`".
const CONWIDTH_MIN: i32 = 320;
const CONWIDTH_ALIGN: i32 = !7;
/// GLQuake's console is opaque past three quarters of the screen, and rises to it at
/// `1.2 * lines` over that (CON-3.2).
const QUARTERS: i32 = 3;
const CONSOLE_ALPHA_RISE: f32 = 1.2;
/// uHexen2's rise, "`alpha = (lines > y) ? 1.0f : 1.1f * lines / y;`" (H2-28.5).
const UHEXEN2_CONSOLE_ALPHA_RISE: f32 = 1.1;
/// GLQuake's 2D layer, 640 wide (REND-13.7), and uHexen2's `vid_config_consize`, "`{"vid_config_consize",
/// "640", CVAR_ARCHIVE}`" (H2-28.4).
pub const CONWIDTH: i32 = 640;
/// `VID_ConWidth`'s least height, "`if (h < 200 /* MIN_HEIGHT */`" (H2-28.4).
const UHEXEN2_LAYER_MIN_HEIGHT: i32 = 200;
/// `GLSLGamma_GammaCorrect`'s contrast, "`q_min(2.0f, q_max(1.0f, vid_contrast.value))`"
/// (REND-13.14).
const CONTRAST_BOUNDS: (f32, f32) = (1.0, 2.0);
/// `AdaptFovx`'s 4:3 screen, `height / width == 0.75` (REND-13.6).
const FOUR_BY_THREE: f32 = 0.75;

/// Whether QuakeSpasm's `AdaptFovx` widens the view for the screen's shape, `fov_adapt`
/// (REND-13.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FovAdapt {
    /// "`if (!scr_fov_adapt.value) return fov_x;`"
    Kept,
    /// The default, "1".
    #[default]
    Adapted,
}

/// QuakeSpasm's screen settings, which its look reads each frame and GLQuake's has none of
/// (REND-13.10): its canvases' scales, the bar's and the console's alphas, the console's
/// width and `fov_adapt`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Canvases {
    /// `scr_menuscale`.
    pub menu_scale: f32,
    /// `scr_sbarscale`.
    pub bar_scale: f32,
    /// `scr_sbaralpha`.
    pub bar_alpha: f32,
    /// `scr_conwidth`.
    pub con_width: f32,
    /// `scr_conscale`.
    pub con_scale: f32,
    /// `scr_crosshairscale`.
    pub crosshair_scale: f32,
    /// `scr_conalpha`.
    pub con_alpha: f32,
    /// `fov_adapt`.
    pub fov_adapt: FovAdapt,
}

impl Default for Canvases {
    fn default() -> Self {
        Self {
            menu_scale: SCR_MENUSCALE,
            bar_scale: SCR_SBARSCALE,
            bar_alpha: SCR_SBARALPHA,
            con_width: SCR_CONWIDTH,
            con_scale: SCR_CONSCALE,
            crosshair_scale: SCR_CROSSHAIRSCALE,
            con_alpha: SCR_CONALPHA,
            fov_adapt: FovAdapt::Adapted,
        }
    }
}

impl Canvases {
    /// The settings `setting` gives by name.
    pub fn read(setting: impl Fn(&str) -> f32) -> Self {
        Self {
            menu_scale: setting("scr_menuscale"),
            bar_scale: setting("scr_sbarscale"),
            bar_alpha: setting("scr_sbaralpha"),
            con_width: setting("scr_conwidth"),
            con_scale: setting("scr_conscale"),
            crosshair_scale: setting("scr_crosshairscale"),
            con_alpha: setting("scr_conalpha"),
            fov_adapt: if setting("fov_adapt") == 0.0 {
                FovAdapt::Kept
            } else {
                FovAdapt::Adapted
            },
        }
    }

    /// The bar's canvas's scale on a screen `width` wide: "`s = CLAMP (1.0f,
    /// scr_sbarscale.value, (float)glwidth / 320.0f);`".
    #[must_use]
    pub fn bar(&self, width: i32) -> f32 {
        clamp(1.0, self.bar_scale, f32_of(width) / BAR_SIZE[0])
    }

    /// The bar's width on a screen `width` wide, the most `Sbar_Draw` leaves untiled: "`w =
    /// CLAMP (320.0f, scr_sbarscale.value * 320.0f, (float)glwidth);`".
    #[must_use]
    pub(crate) fn bar_width(&self, width: i32) -> f32 {
        clamp(BAR_SIZE[0], self.bar_scale * BAR_SIZE[0], f32_of(width))
    }

    /// The menu canvas's scale on `screen`: "`s = q_min((float)glwidth / 320.0f,
    /// (float)glheight / 200.0f); s = CLAMP (1.0f, scr_menuscale.value, s);`".
    #[must_use]
    pub fn menu(&self, [width, height]: [i32; 2]) -> f32 {
        let fit = (f32_of(width) / MENU_SIZE[0]).min(f32_of(height) / MENU_SIZE[1]);
        clamp(1.0, self.menu_scale, fit)
    }

    /// The crosshair canvas's scale: "`s = CLAMP (1.0f, scr_crosshairscale.value, 10.0f);`".
    #[must_use]
    pub fn crosshair(&self) -> f32 {
        clamp(1.0, self.crosshair_scale, CROSSHAIR_SCALE_MAX)
    }

    /// `SCR_Conwidth_f`'s `vid.conwidth` and `vid.conheight` on `screen`: `scr_conwidth`
    /// when above 0, else the width over `scr_conscale` when that is, else the screen's, held
    /// to 320 and the screen's width and rounded down to a multiple of 8; the height keeps
    /// the screen's shape.
    #[must_use]
    pub fn console(&self, [width, height]: [i32; 2]) -> [i32; 2] {
        let chosen = if self.con_width > 0.0 {
            float_to_int(self.con_width)
        } else if self.con_scale > 0.0 {
            float_to_int(f32_of(width) / self.con_scale)
        } else {
            width
        };
        let con_width = clamp_int(CONWIDTH_MIN, chosen, width) & CONWIDTH_ALIGN;
        let con_height = con_width
            .saturating_mul(height)
            .checked_div(width)
            .unwrap_or(height);
        [con_width, con_height]
    }
}

/// `CLAMP (minval, val, maxval)`: "`(val < minval) ? minval : ((val > maxval) ? maxval :
/// val)`", so `minval` wins only below it and `maxval` above, even when below `minval`.
fn clamp(min: f32, value: f32, max: f32) -> f32 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

/// `CLAMP` on ints.
const fn clamp_int(min: i32, value: i32, max: i32) -> i32 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

/// The look of a frame: how the palette is corrected, how textures are filtered, whether
/// fullbright texels glow, how bright light can be and how wide the view is (REND-13).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    /// QuakeSpasm's defaults: `gamma 1`, trilinear filtering, `gl_fullbrights 1`,
    /// `gl_overbright 1` and `fov_adapt 1` (REND-13.1).
    #[default]
    QuakeSpasm,
    /// GLQuake's, as REND-1 to REND-5 describe it (REND-13.1).
    GlQuake,
    /// uHexen2's GL build's with its shipped settings, Hexen II's (H2-28.1): GLQuake's one 2D
    /// layer and texture mode, its RGBA lightmaps unshifted, gamma 1 over the whole frame and
    /// `fov_adapt` 1. Where uHexen2 has nothing to say, a Quake case alone, it is GLQuake's,
    /// which its GL build comes from.
    Hexen2,
}

impl Look {
    /// Whether the console's background carries the engine's version, as uHexen2's does
    /// (H2-28.5).
    #[must_use]
    pub const fn watermarks_console(self) -> bool {
        match self {
            Self::Hexen2 => true,
            Self::QuakeSpasm | Self::GlQuake => false,
        }
    }

    /// The look `profile` is drawn in when none is chosen: QuakeSpasm's for Quake and QuakeWorld
    /// (REND-13.1), uHexen2's GL build's for Hexen II (H2-28.1), whatever the engine.
    #[must_use]
    pub const fn default_for(profile: qc_progs::GameProfile) -> Self {
        match profile.game() {
            qc_progs::Game::Quake | qc_progs::Game::QuakeWorld => Self::QuakeSpasm,
            qc_progs::Game::Hexen2 => Self::Hexen2,
        }
    }

    /// The 8-bit pixels of `texture`'s first mip level as this look uploads them: QuakeSpasm's
    /// `TexMgr_LoadImage8` "`HACK HACK HACK -- taken from tomazquake`" copies the bottom row
    /// over the top one of a 32 by 32 texture named with `shot1sid` whose 1024 pixels' CRC is
    /// 65393, b_shell1.bsp's (REND-13.27); GLQuake's as they are.
    #[must_use]
    pub fn texture_pixels<'t>(self, texture: &'t qs_bsp::Texture<'_>) -> Cow<'t, [u8]> {
        let pixels = texture.mip(0).unwrap_or_default();
        let named = texture
            .name
            .windows(SHOT1SID.len())
            .any(|window| window == SHOT1SID);
        match self {
            Self::QuakeSpasm
                if named
                    && (texture.width, texture.height) == SHOT1SID_SIZE
                    && pixels.get(..SHOT1SID_BYTES).map(crc_block) == Some(SHOT1SID_CRC) =>
            {
                let mut fixed = pixels.to_vec();
                fixed.copy_within(SHOT1SID_BYTES - SHOT1SID_ROW..SHOT1SID_BYTES, 0);
                Cow::Owned(fixed)
            }
            Self::QuakeSpasm | Self::GlQuake | Self::Hexen2 => Cow::Borrowed(pixels),
        }
    }

    /// The palette's gamma when the caller gives none: QuakeSpasm's `gamma` "1" leaves the
    /// palette as it is (REND-13.2), as uHexen2's does, which corrects the whole frame
    /// (H2-28.3); GLQuake's 0.7 brightens it (REND-3.1).
    #[must_use]
    pub const fn gamma(self) -> f32 {
        match self {
            Self::QuakeSpasm | Self::Hexen2 => 1.0,
            Self::GlQuake => GAMMA,
        }
    }

    /// `Draw_FadeScreen`'s black over the view behind a menu: QuakeSpasm's "`glColor4f (0, 0,
    /// 0, 0.5)`", GLQuake's 0.8 (REND-13.7); uHexen2's fade is gold (H2-27.13), so a Quake menu
    /// in its look darkens as GLQuake's does (H2-28.1).
    #[must_use]
    pub(crate) const fn fade_alpha(self) -> f32 {
        match self {
            Self::QuakeSpasm => QUAKESPASM_FADE,
            Self::GlQuake | Self::Hexen2 => GLQUAKE_FADE,
        }
    }

    /// The console background's alpha for a console `lines` high on a screen `height` high,
    /// `forced` up or not: QuakeSpasm's "`alpha = (con_forcedup) ? 1.0f : scr_conalpha.value`"
    /// (REND-13.10); GLQuake's opaque past three quarters of the screen, else `1.2 * lines`
    /// over that (CON-3.2, REND-13.7); uHexen2's the same with `1.1` (H2-28.5).
    #[must_use]
    pub(crate) fn console_alpha(
        self,
        lines: i32,
        height: i32,
        forced: ConsoleHold,
        canvases: &Canvases,
    ) -> f32 {
        match self {
            Self::QuakeSpasm if forced == ConsoleHold::Forced => 1.0,
            Self::QuakeSpasm => canvases.con_alpha,
            Self::GlQuake | Self::Hexen2 => {
                let rise = match self {
                    Self::Hexen2 => UHEXEN2_CONSOLE_ALPHA_RISE,
                    Self::QuakeSpasm | Self::GlQuake => CONSOLE_ALPHA_RISE,
                };
                let three_quarters = height.saturating_mul(QUARTERS) >> 2;
                if lines > three_quarters {
                    1.0
                } else {
                    (rise * f32_of(lines) / f32_of(three_quarters.max(1))).min(1.0)
                }
            }
        }
    }

    /// The contrast the whole frame is multiplied by for the `contrast` setting `contrast`
    /// (REND-13.14): QuakeSpasm's "`q_min(2.0f, q_max(1.0f, vid_contrast.value))`"; GLQuake
    /// and uHexen2 have none, so 1 there (H2-28.3).
    #[must_use]
    pub const fn frame_contrast(self, contrast: f32) -> f32 {
        match self {
            Self::QuakeSpasm => CONTRAST_BOUNDS.1.min(CONTRAST_BOUNDS.0.max(contrast)),
            Self::GlQuake | Self::Hexen2 => 1.0,
        }
    }

    /// The gamma the whole frame is raised to for the `gamma` setting `gamma` (REND-13.14):
    /// QuakeSpasm's `GLSLGamma_GammaCorrect` applies it, as uHexen2's hardware gamma ramps do
    /// (H2-28.3); GLQuake's palette ramps reach no screen, so 1 there.
    #[must_use]
    pub const fn frame_gamma(self, gamma: f32) -> f32 {
        match self {
            Self::QuakeSpasm | Self::Hexen2 => gamma,
            Self::GlQuake => 1.0,
        }
    }

    /// The gamma the client's blend table is built with for `gamma` (REND-13.14, VIEW-4.7):
    /// GLQuake's `V_UpdatePalette` runs the blend through it; QuakeSpasm's `R_PolyBlend` draws
    /// the blend as it is and corrects the whole frame instead, as uHexen2's does (H2-28.3), so
    /// 1 there.
    #[must_use]
    pub const fn blend_gamma(self, gamma: f32) -> f32 {
        match self {
            Self::QuakeSpasm | Self::Hexen2 => 1.0,
            Self::GlQuake => gamma,
        }
    }

    /// The 2D layer's size on a window `window` across and down, `aspect` its width over its
    /// height (REND-13.7): QuakeSpasm's the window's own, its canvases scaled within it;
    /// GLQuake's 640 wide and as tall as the window's shape; uHexen2's `VID_ConWidth`, its
    /// `vid_config_consize` "640" held to 320 and the window's width, as tall as the window's
    /// shape, or the window's own size when that is under 200 high (H2-28.4).
    #[must_use]
    pub fn layer(self, window: [i32; 2], aspect: f32) -> [i32; 2] {
        match self {
            Self::QuakeSpasm => window,
            Self::GlQuake => [
                CONWIDTH,
                round_to_int(f32_of(CONWIDTH) / aspect.max(MIN_ASPECT)),
            ],
            Self::Hexen2 => {
                let [width, height] = window;
                // "`if (w < MIN_WIDTH) w = MIN_WIDTH; else if (w > modelist[modenum].width) w =
                // modelist[modenum].width;`", 640 being above the least.
                let w = CONWIDTH.min(width);
                // "`h = w * modelist[modenum].height / modelist[modenum].width;`"
                let h = w
                    .saturating_mul(height)
                    .checked_div(width)
                    .unwrap_or(height);
                // "`if (h < 200 /* MIN_HEIGHT */ || ...)`": the mode's own size.
                if h < UHEXEN2_LAYER_MIN_HEIGHT {
                    window
                } else {
                    [w, h]
                }
            }
        }
    }

    /// The client's 2D layout in this look (REND-13.10): uHexen2's is GLQuake's one layer
    /// (H2-28.4).
    #[must_use]
    pub const fn layout(self) -> Layout {
        match self {
            Self::GlQuake | Self::Hexen2 => Layout::GlQuake,
            Self::QuakeSpasm => Layout::QuakeSpasm,
        }
    }

    /// The layer the console and its notify lines are laid out on for a 2D layer of `screen`:
    /// GLQuake's and uHexen2's the layer itself, QuakeSpasm's `vid.conwidth` by
    /// `vid.conheight` (REND-13.10, H2-28.4).
    #[must_use]
    pub fn console_size(self, screen: [i32; 2], canvases: &Canvases) -> [i32; 2] {
        match self {
            Self::GlQuake | Self::Hexen2 => screen,
            Self::QuakeSpasm => canvases.console(screen),
        }
    }

    /// `SCR_CalcRefdef`'s `sb_lines` for `size` and the bar's layout on a screen `width` wide
    /// (VIEW-6.4): GLQuake's and QuakeWorld's by the view size (QW-16.1); QuakeSpasm's 0 "`if
    /// (size >= 120 || cl.intermission || scr_sbaralpha.value < 1)`", else "`24 * scale`" from
    /// 110 and "`48 * scale`" below, by the bar canvas's scale (REND-13.10).
    #[must_use]
    pub fn bar_lines(
        self,
        (size, bar): (ViewSize, BarLayout),
        width: i32,
        canvases: &Canvases,
    ) -> i32 {
        match (self, bar, size) {
            // H2-23.3: "`if (scr_viewsize.integer >= 110) sb_lines = 0; else sb_lines = 36;`",
            // and 0 in an intermission.
            (_, BarLayout::Hexen2, ViewSize::Intermission(_)) => 0,
            (_, BarLayout::Hexen2, ViewSize::Playing(viewsize)) => {
                if float_to_int(viewsize) >= HEXEN2_VIEWSIZE_NO_BAR {
                    0
                } else {
                    HEXEN2_SB_LINES
                }
            }
            (Self::GlQuake | Self::Hexen2, _, _)
            | (Self::QuakeSpasm, BarLayout::QuakeWorld(_), _) => size.bar_lines(),
            (
                Self::QuakeSpasm,
                BarLayout::Centred | BarLayout::Across,
                ViewSize::Intermission(_),
            ) => 0,
            (Self::QuakeSpasm, BarLayout::Centred | BarLayout::Across, ViewSize::Playing(_))
                if canvases.bar_alpha < 1.0 =>
            {
                0
            }
            (Self::QuakeSpasm, BarLayout::Centred | BarLayout::Across, ViewSize::Playing(_)) => {
                float_to_int(f32_of(size.bar_lines()) * canvases.bar(width))
            }
        }
    }

    /// `SCR_CalcRefdef`'s view rectangle, `[x, y, width, height]` on a 2D layer of `screen`,
    /// for `size` and the bar's layout (VIEW-6.4); QuakeWorld's heads-up bar leaves the view
    /// the whole screen, "`if (!cl_sbar.value && full) h = vid.height;`" (QW-16.1). GLQuake's takes an intermission as 120, "intermission is always
    /// full screen", leaves `sb_lines` for the bar below a full view and centres a smaller one
    /// above it; QuakeSpasm's centres the view above its `sb_lines`, none with its default
    /// `scr_sbaralpha` "0.75" (REND-13.10), an intermission or not.
    #[must_use]
    pub fn view_rect(
        self,
        screen: [i32; 2],
        (size, bar): (ViewSize, BarLayout),
        canvases: &Canvases,
    ) -> [i32; 4] {
        let [width, height] = screen;
        let sb_lines = if bar.heads_up() {
            0
        } else {
            self.bar_lines((size, bar), width, canvases)
        };
        let (w, h) = (f32_of(width), f32_of(height));
        match bar {
            BarLayout::Hexen2 => return Self::hexen2_view_rect(screen, size, sb_lines),
            BarLayout::Centred | BarLayout::Across | BarLayout::QuakeWorld(_) => {}
        }
        match self {
            Self::GlQuake | Self::Hexen2 => {
                // "`if (cl.intermission) size = 120;`"
                let viewsize = match size {
                    ViewSize::Playing(viewsize) => viewsize,
                    ViewSize::Intermission(_) => VIEWSIZE_NO_BAR,
                };
                // "`if (scr_viewsize.value >= 100.0) { full = true; size = 100.0; }`"
                let full = viewsize >= FULL_VIEWSIZE;
                let size = viewsize.min(FULL_VIEWSIZE) / FULL_VIEWSIZE;
                let rest = height.saturating_sub(sb_lines);
                let mut vw = float_to_int(w * size);
                let mut size = size;
                if vw < MIN_VIEW_WIDTH {
                    size = f32_of(MIN_VIEW_WIDTH) / f32_of(vw);
                    vw = MIN_VIEW_WIDTH;
                }
                let vh = float_to_int(h * size).min(rest).min(height);
                let x = width.saturating_sub(vw).checked_div(2).unwrap_or(0);
                let y = if full {
                    0
                } else {
                    rest.saturating_sub(vh).checked_div(2).unwrap_or(0)
                };
                [x, y, vw, vh]
            }
            Self::QuakeSpasm => {
                let (ViewSize::Playing(viewsize) | ViewSize::Intermission(viewsize)) = size;
                let size = viewsize.min(FULL_VIEWSIZE) / FULL_VIEWSIZE;
                // "`q_max(glwidth * size, 96.0f)`" and "`q_min((int)(glheight * size),
                // glheight - sb_lines); //make room for sbar`".
                let vw = float_to_int((w * size).max(f32_of(MIN_VIEW_WIDTH)));
                let vh = float_to_int(h * size).min(height.saturating_sub(sb_lines));
                let x = width.saturating_sub(vw).checked_div(2).unwrap_or(0);
                let y = height
                    .saturating_sub(sb_lines)
                    .saturating_sub(vh)
                    .checked_div(2)
                    .unwrap_or(0);
                [x, y, vw, vh]
            }
        }
    }

    /// Hexen II's `SCR_CalcRefdef` (H2-23.3): the view `scr_viewsize` of the screen, at most
    /// all of it and all of it in an intermission, at least 96 wide, above `sb_lines`, centred
    /// across and in the height the bar leaves.
    fn hexen2_view_rect(screen: [i32; 2], size: ViewSize, sb_lines: i32) -> [i32; 4] {
        let [width, height] = screen;
        // "`size = scr_viewsize.integer > 100 ? 100.0 : scr_viewsize.integer;`"
        let size = match size {
            ViewSize::Playing(viewsize) => f32_of(float_to_int(viewsize)).min(FULL_VIEWSIZE),
            ViewSize::Intermission(_) => FULL_VIEWSIZE,
        } / FULL_VIEWSIZE;
        let rest = height.saturating_sub(sb_lines);
        let (mut vw, mut size) = (float_to_int(f32_of(width) * size), size);
        if vw < MIN_VIEW_WIDTH {
            size = f32_of(MIN_VIEW_WIDTH) / f32_of(width);
            vw = MIN_VIEW_WIDTH;
        }
        let vh = float_to_int(f32_of(height) * size).min(rest);
        let x = width.saturating_sub(vw).checked_div(2).unwrap_or(0);
        let y = rest.saturating_sub(vh).checked_div(2).unwrap_or(0);
        [x, y, vw, vh]
    }

    /// The field of view across for `fov_x` on an image `aspect` wide per unit of height:
    /// QuakeSpasm's `AdaptFovx` with `fov_adapt` set, which keeps the height a 4:3 image of
    /// `fov_x` would have (REND-13.6), and uHexen2's, the same with the same default
    /// (H2-28.8); GLQuake's is `fov_x` (REND-3.4).
    #[must_use]
    pub fn fov_x(self, fov_x: f32, aspect: f32, adapt: FovAdapt) -> f32 {
        match (self, adapt) {
            (Self::GlQuake, _) | (Self::QuakeSpasm | Self::Hexen2, FovAdapt::Kept) => fov_x,
            (Self::QuakeSpasm | Self::Hexen2, FovAdapt::Adapted) => adapt_fov_x(fov_x, aspect),
        }
    }
}

/// `AdaptFovx (fov_x, width, height)` with `aspect` for `width / height`: "if ((x = height /
/// width) == 0.75) return fov_x; a = atan(0.75 / x * tan(fov_x / 360 * M_PI)); a = a * 360 /
/// M_PI;", the double results stored in C's float `a` (REND-13.6). An aspect that is not a
/// positive number keeps `fov_x`.
fn adapt_fov_x(fov_x: f32, aspect: f32) -> f32 {
    let x = 1.0 / aspect;
    #[expect(
        clippy::float_cmp_const,
        reason = "spec REND-13.6: AdaptFovx compares height / width with 0.75 exactly"
    )]
    let four_by_three = x == FOUR_BY_THREE;
    if four_by_three || !x.is_finite() || x <= 0.0 {
        return fov_x;
    }
    let a = (f64::from(FOUR_BY_THREE) / f64::from(x)
        * (f64::from(fov_x) / f64::from(FULL_TURN) * core::f64::consts::PI).tan())
    .atan();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "spec REND-13.6: the double stored in AdaptFovx's float a"
    )]
    let a = (a * f64::from(FULL_TURN) / core::f64::consts::PI) as f32;
    a
}

/// `SCR_CalcRefdef`'s view size from which a view is full (VIEW-6.4).
const FULL_VIEWSIZE: f32 = 100.0;
/// Hexen II's `SCR_CalcRefdef`: "`if (scr_viewsize.integer >= 110) sb_lines = 0;`", "`else
/// sb_lines = 36;`" (H2-23.3).
const HEXEN2_VIEWSIZE_NO_BAR: i32 = 110;
const HEXEN2_SB_LINES: i32 = 36;
/// "`if (r_refdef.vrect.width < 96)`": "`min for icons`".
const MIN_VIEW_WIDTH: i32 = 96;

/// C's conversion of a float to an int, toward zero, for a size on a screen.
fn float_to_int(value: f32) -> i32 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "spec VIEW-6.4: a screen size truncated into the int vrect_t holds"
    )]
    let n = value as i32;
    n
}

/// The narrowest shape GLQuake's 2D layer's height is reckoned for, 10 times as tall as wide.
const MIN_ASPECT: f32 = 0.1;

/// A layer's height rounded to the nearest unit.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a rounded height of a few thousand units at most"
)]
fn round_to_int(value: f32) -> i32 {
    value.round() as i32
}

/// A pixel count as a float, exactly for any screen.
fn f32_of(n: i32) -> f32 {
    f32::from(i16::try_from(n).unwrap_or(i16::MAX))
}

#[cfg(test)]
mod tests;
