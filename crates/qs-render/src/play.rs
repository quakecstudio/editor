// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2007-2008 Kristian Duske
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2005-2012 O.Sezer <sezero@users.sourceforge.net>
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/gl_draw.c, Draw_Init, Draw_Character, Draw_Pic, Draw_Fill, GL_Set2D
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/gl_rmain.c, R_DrawViewModel, R_PolyBlend, R_DrawEntitiesOnList
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sbar.c, Sbar_DrawPic, Sbar_DeathmatchOverlay
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/gl_draw.c, Draw_SubPic, Draw_TileClear
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_fog.c, Fog_ParseWorldspawn, Fog_Update, Fog_GetColor, Fog_GetDensity, Fog_FogCommand_f
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_draw.c, GL_SetCanvas, Draw_Fill
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_screen.c, SCR_TileClear, SCR_DrawFPS, SCR_DrawClock, SCR_DrawDevStats
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/gl_draw.c, Draw_FadeScreen, Draw_Init

//! A frame of play: the client's [`Scene`] and [`Hud`] turned into what the renderer draws,
//! `R_RenderView` and the 2D layer over it (REND-4.11, REND-7, REND-10, REND-11, PART-3.2,
//! VIEW-4.6, HUD-1 to HUD-3).

use std::collections::BTreeSet;
use std::sync::Arc;

use qc_builtins::math::q_atof;
use qc_progs::ModelFormats;
use qs_bsp::{Bsp, Submodel};
use qs_client::{
    Anchor, Animation, BarLayout, ClassColors, CrossPixmap, Crosshair, DevStat, DevStats, EntAlpha,
    EntitySlot, Fade, Glare, HUD_SBAR_HEIGHT, Hud, HudItem, LightColor, LmpX, Mixing,
    NET_GRAPH_SIZE, PlayerTexture, Row, Scene, SceneEntity, ScreenPic, ViewSize, Wearing,
};
use qs_mdl::FileKind;
use qs_mdl::animated::AnimatedModel;
use qs_units::{Axis, Vec3};
use qs_wad::{Conchars, QPic, WAD_CONCHARS_TRANSPARENT, Wad};

use crate::alias::{
    AliasEntity, AliasError, AliasKind, AliasLight, AliasModel, PlayerRows, SHADE_SCALE, Shading,
    entity_light,
};
use crate::animated::AnimatedMesh;
use crate::camera::Camera;
use crate::gpu::{
    AliasDraw, Assets, EntityPass, FlatBlend, FlatDraw, FlatFrame, FlatVertex, Fog, MapCallback,
    ModelDepth, ModelFrame, ModelPlacement, PLAYER_SKINS, PlayerSkin, PlayerSlot, Rows, SecondView,
    SkinKey, SkinLevels, SpriteDraw, SpriteFrame, SpritePass, View, ViewRect, ViewSetup,
};
use crate::hexen2::{
    CONCHARS_SIZE, ClassKey, Facing, GlowAt, Glows, Glyphs, Looks, ModelGame, Rotates, SMALL_SIZE,
    SkinBlend, SkinTexels, SkinUpload, Stretch, Turn, crosshair,
};
use crate::images::{ImageFiles, Reading, SkinImage};
use crate::look::{Canvases, Look};
use crate::material::{MaterialFiles, Sort};
use crate::md5::Md5Model;
use crate::mesh::{Image, LitWater, MapMesh, Palette, Placement};
use crate::particles::ParticleFrame;
use crate::picture::PictureFormat;
use crate::skybox::{SkyKeys, Skybox, sky_parse_worldspawn};
use crate::sprite::{Eye, SpriteEntity, SpriteError, SpriteModel, angle_vectors};
use crate::styles::{LightStyles, StyleLerp};
use crate::surfaces::Overbright;
use crate::{AXES, CHANNEL_MAX};

/// The bar's width, which the bar is centred by on a wider screen: `(vid.width - 320)>>1`
/// (HUD-1).
const BAR_WIDTH: i32 = 320;
/// The menus' canvas's height, `CANVAS_MENU`'s 200 (REND-13.7).
const MENU_HEIGHT: i32 = 200;
/// `CANVAS_MENU`'s width, "`glOrtho (0, 640, 200, 0, ...)`", "`doubled width to 640 to
/// accommodate long keybindings`" (REND-13.10).
const MENU_CANVAS_WIDTH: i32 = 640;
/// A console character's side on the screen, `Draw_Character`'s 8 (HUD-3).
const CHAR_SIDE: f32 = 8.0;
/// `conchars`' 16 by 16 grid of glyphs, each 8 pixels a side: a character's row is its high
/// nibble, its column its low (WAD-4.2).
const GLYPHS_ACROSS: usize = 16;
const GLYPH_SIDE: usize = 8;
/// A 2D quad's vertices, two triangles.
const QUAD_VERTICES: u32 = 6;
/// The screen before the window says its size, 640 by 480.
const DEFAULT_SCREEN: [i32; 2] = [640, 480];
/// `if (y <= -8) return`: a character wholly above the screen is not drawn (HUD-1.7).
const CHAR_OFF_TOP: i32 = -8;
/// The palette index a picture does not draw, `GL_LoadPicTexture`'s alpha (HUD-1).
const PIC_TRANSPARENT: u8 = 255;
/// `Draw_CachePicNoTrans`' "`pal(31) == pal(255) == FCFCFC (white)`" (H2-24.5).
const OPAQUE_WHITE: u8 = 31;
/// The name the console characters are kept under among the pictures.
const CONCHARS: &str = "conchars";
/// Hexen II's status bar font, `W_GetLumpName("tinyfont")` (H2-23.1).
const SMALL_CHARS: &str = "tinyfont";
/// `Draw_Init`'s error for a console font of the wrong size.
const HEXEN2_CONCHARS_SIZE_ERROR: &str = "gfx/menu/conchars.lmp: bad size.";
/// Hexen II's big menu font, by its name among the pictures (H2-27.1).
const BIGFONT: &str = "bigfont";
/// The big font's cells: 20 pixels square, eight to a row of the texture's width and four to
/// its height, "`xsize = 0.125; ysize = 0.25;`".
const BIG_CELL_SIDE: f32 = 20.0;
const BIG_COLUMNS: u8 = 8;
const BIG_CELL_WIDTH: f32 = 0.125;
const BIG_CELL_HEIGHT: f32 = 0.25;
/// The net graph's texture, `netgraphtexture` (QW-17.2).
const NET_GRAPH: &str = "netgraph";
/// Its texels, "`ngraph_texels[NET_GRAPHHEIGHT][NET_TIMINGS]`".
const NET_GRAPH_TEXELS: usize = NET_GRAPH_SIZE[0] * NET_GRAPH_SIZE[1];
/// The console's background (CON-3.2).
const CONBACK: &str = "gfx/conback.lmp";
/// `SCR_Init`'s `scr_net = Draw_PicFromWad ("net");` and `scr_turtle = Draw_PicFromWad
/// ("turtle");` (VIEW-7.3, VIEW-7.4).
const NET: &str = "net";
const TURTLE: &str = "turtle";
/// `SCR_DrawNet`'s "`scr_vrect.x+64`".
const NET_X: i32 = 64;
/// `SCR_DrawPause`'s picture (VIEW-7.6).
const PAUSE: &str = "gfx/pause.lmp";
/// `SCR_DrawLoading`'s picture (VIEW-7.7).
const LOADING: &str = "gfx/loading.lmp";
/// `SCR_DrawPause`'s "`- 48`", the bar's rows it is raised above.
const PAUSE_RAISE: i32 = 48;
/// QuakeSpasm's `SCR_DrawPause`'s "`(240 - 48 - pic->height)/2`".
const PAUSE_MENU_HEIGHT: i32 = 240;
/// A character's side in the 2D layer's units, 8 (HUD-1.7).
const CHAR_COLUMN: i32 = 8;
/// `SCR_DrawClock`'s "`seconds/10, seconds%10`".
const DECIMAL: i32 = 10;
/// `SCR_DrawDevStats`' "`int y = 25-9;`": the canvas's 25 lines.
const DEV_STATS_LINES: i32 = 25;
/// Its "`//9=number of lines to print`".
const DEV_STATS_ROWS: i32 = 9;
/// Its box's "`19*8`": the 19 columns of a line.
const DEV_STATS_COLUMNS: i32 = 19;
/// Its box's alpha, "`Draw_Fill (..., 0, 0.5)`".
const DEV_STATS_ALPHA: f32 = 0.5;
/// The picture `Draw_TileClear` repeats, `draw_backtile = Draw_PicFromWad ("backtile")`
/// (VIEW-6.7).
const BACKTILE: &str = "backtile";
/// `Draw_TileClear`'s texture coordinates, "`x/64.0`": the tile's side on the 2D layer.
const TILE_SIDE: i32 = 64;
/// QuakeWorld's crosshair texture's name, `GL_LoadTexture ("crosshair", 8, 8, cs_data, ...)`
/// (VIEW-6.3).
const CROSSHAIR: &str = "crosshair";
/// `cs_data`, QuakeWorld's 8 by 8 cross (`QW/client/gl_draw.c`): 0xff transparent, 0xfe
/// palette colour 254.
const CROSSHAIR_DATA: [u8; 64] = [
    0xff, 0xff, 0xff, 0xfe, 0xff, 0xff, 0xff, 0xff, //
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, //
    0xff, 0xff, 0xff, 0xfe, 0xff, 0xff, 0xff, 0xff, //
    0xfe, 0xff, 0xfe, 0xff, 0xfe, 0xff, 0xfe, 0xff, //
    0xff, 0xff, 0xff, 0xfe, 0xff, 0xff, 0xff, 0xff, //
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, //
    0xff, 0xff, 0xff, 0xfe, 0xff, 0xff, 0xff, 0xff, //
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, //
];
/// Hexen II's fade, uHexen2's GL `Draw_FadeScreen`'s "`248.0/255.0, 220.0/255.0,
/// 120.0/255.0`" at 0.1, and its specks' 0.018 (H2-27.13).
const HEXEN2_FADE_GOLD: [u8; 3] = [248, 220, 120];
const HEXEN2_FADE_ALPHA: f32 = 0.1;
const HEXEN2_SPECK_ALPHA: f32 = 0.018;
/// Hexen II's crosshair texture's name, uHexen2's `GL_LoadPixmap ("crosshair", cs_data)`
/// under its own name here (H2-25.14).
const CROSSHAIR_HEXEN2: &str = "crosshair_hexen2";
/// The cross's side as `cs_data` holds it and as `Draw_Crosshair` draws it: `glVertex2f (x -
/// 4, y - 4)` to `(x+12, y+12)` (VIEW-6.3).
const CROSSHAIR_SIDE: usize = 8;
const CROSSHAIR_DRAWN: f32 = 16.0;
const CROSSHAIR_BACK: i32 = 4;
/// The character QuakeSpasm's crosshair draws, `'+'`.
const CROSSHAIR_CHAR: u8 = b'+';
/// A colour that leaves a texel as it is.
const WHITE: [f32; 4] = [1.0; 4];

/// Why play could not be set up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayError {
    /// A model the server precached could not be read.
    Model(String),
    /// `gfx.wad` or a picture in it could not be read.
    Wad(String),
}

impl core::fmt::Display for PlayError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Model(message) | Self::Wad(message) => f.write_str(message),
        }
    }
}

impl core::error::Error for PlayError {}

impl From<AliasError> for PlayError {
    fn from(error: AliasError) -> Self {
        Self::Model(error.to_string())
    }
}

impl From<SpriteError> for PlayError {
    fn from(error: SpriteError) -> Self {
        Self::Model(error.to_string())
    }
}

/// The 2D pictures by name: `gfx.wad`'s lumps, the `gfx/*.lmp` files and the console
/// characters, each an image the renderer is made with (HUD-1 to HUD-3).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pics {
    names: Vec<String>,
    images: Vec<Image>,
    /// `draw_chars`, the `conchars` lump's palette indices, which the remote screenshot's
    /// text reads (QW-18.4).
    draw_chars: Vec<u8>,
    /// The grid the console font's characters are cut from, Hexen II's once its font is
    /// added (H2-23.1).
    glyphs: Glyphs,
}

impl Pics {
    /// No pictures yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            names: Vec::new(),
            images: Vec::new(),
            draw_chars: Vec::new(),
            glyphs: Glyphs::Quake,
        }
    }

    /// `draw_chars`: the `conchars` lump as `gfx.wad` holds it, empty before one is read.
    pub(crate) fn draw_chars(&self) -> &[u8] {
        &self.draw_chars
    }

    /// Adds every picture lump of `gfx.wad` (`wad`) by its name, and `conchars` with its
    /// index 0 transparent, as `Draw_Init` loads them (WAD-4.2).
    ///
    /// # Errors
    ///
    /// [`PlayError::Wad`] when the WAD cannot be read; a lump that is not a picture is
    /// skipped.
    pub fn add_wad(&mut self, wad: &[u8], palette: &Palette) -> Result<(), PlayError> {
        let wad = Wad::read(wad).map_err(|e| PlayError::Wad(format!("gfx.wad: {e}")))?;
        for lump in wad.lumps() {
            let name = String::from_utf8_lossy(lump.name.as_bytes()).into_owned();
            let Ok(data) = wad.data(lump) else {
                continue;
            };
            // H2-23.1: Hexen II's status bar font, a lump of no header.
            if name == SMALL_CHARS {
                if let Some(image) = palette.font_image(data, SMALL_SIZE) {
                    self.add(&name, image);
                }
            } else if name == CONCHARS {
                if let Ok(chars) = Conchars::parse(data) {
                    data.clone_into(&mut self.draw_chars);
                    self.add(&name, palette.conchars_image(&chars));
                }
            } else if let Ok(pic) = QPic::parse(data) {
                self.add(&name, palette.pic_image(&pic));
            }
        }
        // QuakeWorld's `Draw_Init`: "`cs_texture = GL_LoadTexture ("crosshair", 8, 8,
        // cs_data, false, true);`" (VIEW-6.3).
        self.add(
            CROSSHAIR,
            palette.pic_image(&QPic {
                width: CROSSHAIR_SIDE,
                height: CROSSHAIR_SIDE,
                pixels: &CROSSHAIR_DATA,
            }),
        );
        // H2-25.14: uHexen2's `Draw_Init`, "`cs_texture = GL_LoadPixmap ("crosshair",
        // cs_data);`".
        self.add(CROSSHAIR_HEXEN2, crosshair::image());
        // QW-17.2: `R_Init`'s "`netgraphtexture = texture_extension_number;`", which each
        // frame drawing the graph loads again.
        self.add(
            NET_GRAPH,
            palette.net_graph_image(&[PIC_TRANSPARENT; NET_GRAPH_TEXELS]),
        );
        Ok(())
    }

    /// Adds the picture file `path` (such as `gfx/ranking.lmp`), a `qpic_t`.
    ///
    /// # Errors
    ///
    /// [`PlayError::Wad`] when the file is not a picture.
    pub fn add_lmp(
        &mut self,
        path: &str,
        bytes: &[u8],
        palette: &Palette,
    ) -> Result<(), PlayError> {
        let pic = QPic::parse(bytes).map_err(|e| PlayError::Wad(format!("{path}: {e}")))?;
        self.add(path, palette.pic_image(&pic));
        Ok(())
    }

    /// Adds Hexen II's backtile, `gfx/menu/backtile.lmp` (`bytes`), in place of the WAD's:
    /// `Draw_Init`'s `draw_backtile` (H2-23.9).
    ///
    /// # Errors
    ///
    /// [`PlayError::Wad`] when the file is not a picture.
    pub fn add_hexen2_backtile(
        &mut self,
        bytes: &[u8],
        palette: &Palette,
    ) -> Result<(), PlayError> {
        self.add_lmp(BACKTILE, bytes, palette)
    }

    /// Adds Hexen II's console background, `gfx/menu/conback.lmp` (`bytes`), in place of
    /// Quake's `gfx/conback.lmp`: `Draw_Init`'s `conback` (H2-23.10).
    ///
    /// # Errors
    ///
    /// [`PlayError::Wad`] when the file is not a picture.
    pub fn add_hexen2_conback(&mut self, bytes: &[u8], palette: &Palette) -> Result<(), PlayError> {
        self.add_lmp(CONBACK, bytes, palette)
    }

    /// Adds `path`, a picture of `bytes`, opaque: Hexen II's `Draw_CachePicNoTrans`, "Get rid
    /// of transparencies", "`if (dat->data[i] == 255) dat->data[i] = 31;`" (H2-24.5).
    ///
    /// # Errors
    ///
    /// [`PlayError::Wad`] when the picture cannot be read.
    pub fn add_opaque_lmp(
        &mut self,
        path: &str,
        bytes: &[u8],
        palette: &Palette,
    ) -> Result<(), PlayError> {
        let pic = QPic::parse(bytes).map_err(|e| PlayError::Wad(format!("{path}: {e}")))?;
        let pixels: Vec<u8> = pic
            .pixels
            .iter()
            .map(|&p| {
                if p == PIC_TRANSPARENT {
                    OPAQUE_WHITE
                } else {
                    p
                }
            })
            .collect();
        let opaque = QPic {
            pixels: &pixels,
            ..pic
        };
        self.add(path, palette.pic_image(&opaque));
        Ok(())
    }

    /// Adds Hexen II's console font, `gfx/menu/conchars.lmp` (`bytes`), as the console's
    /// characters, cut from its grid of 32 a row (H2-23.1).
    ///
    /// # Errors
    ///
    /// [`PlayError::Wad`] for a file of another size than 256 by 128, `Draw_Init`'s
    /// "`gfx/menu/conchars.lmp: bad size.`".
    pub fn add_hexen2_conchars(
        &mut self,
        bytes: &[u8],
        palette: &Palette,
    ) -> Result<(), PlayError> {
        let [width, height] = CONCHARS_SIZE;
        if bytes.len() != width.saturating_mul(height) {
            return Err(PlayError::Wad(HEXEN2_CONCHARS_SIZE_ERROR.to_owned()));
        }
        let image = palette
            .font_image(bytes, CONCHARS_SIZE)
            .ok_or_else(|| PlayError::Wad(HEXEN2_CONCHARS_SIZE_ERROR.to_owned()))?;
        self.add(CONCHARS, image);
        self.glyphs = Glyphs::Hexen2;
        Ok(())
    }

    /// Adds Hexen II's big menu font, `gfx/menu/bigfont2.lmp` (`bytes`), its 0s transparent as
    /// `Draw_Init` makes them, "`if (p->data[i] == 0) p->data[i] = 255;`" (H2-27.1).
    ///
    /// # Errors
    ///
    /// [`PlayError::Wad`] when the file is not a picture.
    pub fn add_hexen2_bigfont(&mut self, bytes: &[u8], palette: &Palette) -> Result<(), PlayError> {
        let pic = QPic::parse(bytes).map_err(|e| PlayError::Wad(format!("{BIGFONT}: {e}")))?;
        let image = palette
            .font_image(pic.pixels, [pic.width, pic.height])
            .ok_or_else(|| PlayError::Wad(format!("{BIGFONT}: bad size.")))?;
        self.add(BIGFONT, image);
        Ok(())
    }

    /// Adds `image` as `name`, replacing one of that name.
    pub fn add(&mut self, name: &str, image: Image) {
        match self.names.iter().position(|n| n == name) {
            Some(index) => {
                if let Some(slot) = self.images.get_mut(index) {
                    *slot = image;
                }
            }
            None => {
                self.names.push(name.to_owned());
                self.images.push(image);
            }
        }
    }

    /// The index and image of the picture `name`.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<(usize, &Image)> {
        let index = self.names.iter().position(|n| n == name)?;
        Some((index, self.images.get(index)?))
    }

    /// Every picture, by index.
    #[must_use]
    pub fn images(&self) -> &[Image] {
        &self.images
    }
}

impl Palette {
    /// A picture's pixels through this palette, index 255 transparent.
    /// `R_NetGraph`'s "`d_8to24table[ngraph_texels[y][x]]`" (QW-17.2): each texel's colour,
    /// 255 keeping its colour with no alpha, "`d_8to24table[255] &= 0xffffff;`".
    fn net_graph_image(&self, texels: &[u8]) -> Image {
        let [width, height] = NET_GRAPH_SIZE.map(|n| u32::try_from(n).unwrap_or(0));
        Image {
            width,
            height,
            rgba: texels
                .iter()
                .flat_map(|&p| {
                    let [r, g, b, a] = self.rgba(p);
                    [r, g, b, if p == PIC_TRANSPARENT { 0 } else { a }]
                })
                .collect(),
        }
    }

    pub(crate) fn pic_image(&self, pic: &QPic<'_>) -> Image {
        let mut rgba: Vec<u8> = pic
            .pixels
            .iter()
            .flat_map(|&p| {
                if p == PIC_TRANSPARENT {
                    [0, 0, 0, 0]
                } else {
                    self.rgba(p)
                }
            })
            .collect();
        // A picture with no texels, as Hexen II's `gfx.wad` holds, is one transparent texel:
        // a texture is at least 1 by 1.
        if rgba.is_empty() {
            rgba = vec![0; crate::RGBA_BYTES];
        }
        Image {
            width: u32::try_from(pic.width).unwrap_or(0).max(1),
            height: u32::try_from(pic.height).unwrap_or(0).max(1),
            rgba,
        }
    }

    /// `conchars` through this palette, index 0 transparent: `Draw_Init` sets every 0 to 255,
    /// "proper transparent color" (WAD-4.2).
    fn conchars_image(&self, chars: &Conchars<'_>) -> Image {
        let mut rgba = Vec::new();
        // The glyphs row by row of the 16 by 16 grid, each 8 rows of 8 pixels.
        let glyphs: Vec<[u8; 64]> = (0..=u8::MAX).map(|n| chars.glyph(n)).collect();
        for row in 0..GLYPHS_ACROSS {
            for line in 0..GLYPH_SIDE {
                for column in 0..GLYPHS_ACROSS {
                    let glyph =
                        glyphs.get(row.saturating_mul(GLYPHS_ACROSS).saturating_add(column));
                    for x in 0..GLYPH_SIDE {
                        let p = glyph
                            .and_then(|g| g.get(line.saturating_mul(GLYPH_SIDE).saturating_add(x)))
                            .copied()
                            .unwrap_or(WAD_CONCHARS_TRANSPARENT);
                        if p == WAD_CONCHARS_TRANSPARENT {
                            rgba.extend([0, 0, 0, 0]);
                        } else {
                            rgba.extend(self.rgba(p));
                        }
                    }
                }
            }
        }
        Image::square(qs_wad::WAD_CONCHARS_SIZE, rgba)
    }
}

/// A precached model as the renderer draws it.
#[derive(Clone, Debug, PartialEq)]
enum Model {
    /// An `.mdl`, and the index of its first skin among the renderer's skins.
    Alias(AliasModel, usize),
    /// The MD5 model that replaces an `.mdl`, and its first skin's index (REND-12.1).
    Md5(Md5Model, usize),
    /// An IQM or a Half-Life model, and its first picture's index (FTEMDL-16).
    Animated(AnimatedMesh, usize),
    /// A `.spr`, and the index of its first frame among the renderer's frames.
    Sprite(SpriteModel, usize),
    /// A brush model of the map, `*n`: the mesh's model `n`.
    Submodel(usize),
    /// A brush model of its own BSP, whose instances the mesh holds by entity.
    External,
    /// Not precached, or not a model that is drawn.
    None,
}

/// What the renderer needs besides the mesh to draw a client's frames.
#[derive(Clone, Debug, PartialEq)]
pub struct Play {
    palette: Palette,
    pics: Pics,
    /// The names of pictures that have no file, or one that does not read.
    missing: BTreeSet<String>,
    /// Each precached model, by the client's index.
    models: Vec<Model>,
    skins: Vec<Image>,
    /// Each skin with fullbright texels split in two, its texels with them black and its glow
    /// of them alone (REND-13.24, REND-13.15).
    skin_splits: Vec<Option<[Image; 2]>>,
    /// How each skin is read, for those that a material names; the rest are read as usual.
    skin_readings: Vec<Reading>,
    frames: Vec<Image>,
    /// Each external brush model instance: its entity number and the mesh's model index.
    instances: Vec<(EntitySlot, usize)>,
    /// The map's fog, and its fades (REND-10.1 to REND-10.3).
    pub fog: FogState,
    /// `r_wateralpha` (REND-9.1, H2-22.4).
    pub water_alpha: f32,
    /// Which game's rules the models' skins are uploaded by (H2-22.7).
    pub model_game: ModelGame,
    /// Which files of models are read.
    pub model_formats: ModelFormats,
    /// The scripts that say how the surfaces of IQM and Half-Life models are drawn (FTEMAT-2).
    pub materials: MaterialFiles,
    /// `skyfog` (REND-8.1).
    pub skyfog: f32,
    /// The 2D layer's size, `vid.width` and `vid.height` (HUD-1).
    pub screen: [i32; 2],
    /// The depth brush entities are drawn at: behind the world's faces they are flush with,
    /// Ironwail's `gl_zfix`, or as GLQuake draws them (REND-1.16).
    pub zfix: ModelDepth,
    /// How the light styles blend from letter to letter, Ironwail's `r_lerplightstyles`
    /// (REND-5.8).
    pub style_lerp: StyleLerp,
    /// Whether lit water is drawn lit, `r_litwater` (REND-2.7).
    pub water: LitWater,
    /// Whether players wear their colours, `gl_nocolors` (REND-4.14).
    pub colors: PlayerColors,
    /// Whether an `.mdl` is drawn as the rerelease's MD5 model where there is one
    /// (REND-12.1).
    pub md5_models: bool,
    /// The look the view's width and the 2D layer are drawn in, the mesh's (REND-13).
    pub look: Look,
    /// The `contrast` setting, which QuakeSpasm's look multiplies every fragment by
    /// (REND-13.14).
    pub contrast: f32,
    /// The `gamma` setting, which QuakeSpasm's look raises every fragment to (REND-13.14).
    pub gamma: f32,
    /// QuakeSpasm's screen settings, which its look reads (REND-13.10).
    pub canvases: Canvases,
    /// Hexen II's `gl_playermip.integer`, which a player's class skin is shrunk by (H2-22.9).
    pub player_mip: i32,
    /// Which of Hexen II's glows are drawn (H2-22.11).
    pub glows: Glows,
    /// Each player slot's translated skin (REND-4.13).
    player_skins: PlayerSkins,
    /// Hexen II's `gfx/player.lmp`, read with the models (H2-22.9).
    class_colors: Option<ClassColors>,
    /// Each class model's precache index, `player_models` (H2-22.9).
    class_models: [Option<usize>; CLASS_MODELS.len()],
    /// Hexen II's `gl_extra_textures`, the skins from [`FIRST_EXTRA_SKIN`] on, by their index
    /// among [`Play::skins`] (H2-22.10).
    extra_skins: Vec<Option<usize>>,
    /// The skybox the worldspawn names (REND-8.2), and the box once read.
    sky: SkyKeys,
    skybox: Option<Skybox>,
}

/// Whether players wear their colours: `gl_nocolors` 0 or not (REND-4.14).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlayerColors {
    /// `gl_nocolors 0`: each player is drawn in its colours.
    #[default]
    Worn,
    /// `gl_nocolors` set: each player is drawn in its model's own skin.
    Off,
}

impl PlayerColors {
    /// The colours that `entity` has of its own or of its player, or those of what is no player's.
    fn rows(self, scene: &Scene, entity: &SceneEntity) -> PlayerRows {
        let slot = usize::try_from(entity.colormap).unwrap_or(0).checked_sub(1);
        let worn = slot.and_then(|slot| scene.colors.get(slot).copied());
        match (self, entity.paint.colors.or(worn)) {
            (Self::Worn, Some(colors)) => PlayerRows::of(colors),
            (Self::Worn, None) | (Self::Off, _) => PlayerRows::USUAL,
        }
    }
}

/// Hexen II's `player_models`, by class from 1: the models a player wears its class's colours
/// on, whose last single skins are `player_8bit_texels` (H2-22.9).
const CLASS_MODELS: [&str; 5] = [
    "models/paladin.mdl",
    "models/crusader.mdl",
    "models/necro.mdl",
    "models/assassin.mdl",
    "models/succubus.mdl",
];
/// "`if (skinnum >= 100)`" and "`if (skinnum > 255) Sys_Error`": the skin numbers Hexen II
/// reads from `gfx/skin%d.lmp` (H2-22.10).
const FIRST_EXTRA_SKIN: usize = 100;
const LAST_EXTRA_SKIN: usize = 255;
/// `gfx/player.lmp`, Hexen II's `playerTranslation` (H2-22.9).
const CLASS_COLORS_LUMP: &str = "gfx/player.lmp";

/// Quake's `MAX_SCOREBOARD`: the player slots whose skins Quake translates (REND-4.13).
const QUAKE_PLAYER_SKINS: usize = 16;

/// Each player slot's translated skin and what it was made from (REND-4.13, QW-25.7).
#[derive(Clone, Debug, Default, PartialEq)]
struct PlayerSkins {
    slots: [Option<PlayerSkin>; PLAYER_SKINS],
    /// The skins that FTE's server gives colours of their own, whatever wears them (FTENET-10.2).
    painted: Vec<PlayerSkin>,
}

impl PlayerSkins {
    /// Slot `slot`'s skin, `model`'s `key.skin` in `key.colors`, made again only when it is
    /// not what the slot holds (`CL_ParseUpdate` and `CL_NewTranslation` calling
    /// `R_TranslatePlayerSkin`).
    fn wear(
        &mut self,
        slot: usize,
        key: SkinKey,
        model: &AliasModel,
        palette: &Palette,
    ) -> Option<PlayerSkin> {
        self.made(slot, key, SkinLevels::Mipmapped, || {
            model.translated(key.skin, key.colors, palette)
        })
    }

    /// Slot `slot`'s skin made by `make` from `key`, made again only when `key` is not what
    /// the slot holds; `None` when `make` makes nothing.
    fn made(
        &mut self,
        slot: usize,
        key: SkinKey,
        levels: SkinLevels,
        make: impl FnOnce() -> Option<Image>,
    ) -> Option<PlayerSkin> {
        let held = self.slots.get_mut(slot)?;
        if held.as_ref().is_none_or(|skin| skin.key != key) {
            *held = Some(PlayerSkin {
                slot: PlayerSlot::new(slot),
                key,
                image: Arc::new(make()?),
                levels,
            });
        }
        held.clone()
    }

    /// `model`'s skin of `key` in its colours, made only once.
    fn paint(&mut self, key: SkinKey, model: &AliasModel, palette: &Palette) -> Option<PlayerSkin> {
        if let Some(made) = self.painted.iter().find(|made| made.key == key) {
            return Some(made.clone());
        }
        let made = PlayerSkin {
            slot: PlayerSlot::new(self.slots.len().saturating_add(self.painted.len())),
            key,
            image: Arc::new(model.translated(key.skin, key.colors, palette)?),
            levels: SkinLevels::Mipmapped,
        };
        self.painted.push(made.clone());
        Some(made)
    }

    /// Slot `slot`'s QuakeWorld texture (QW-25.6), made again only when `texture` is a new
    /// upload; `None` when it makes no texel.
    fn wear_texture(
        &mut self,
        slot: usize,
        model_index: usize,
        texture: &PlayerTexture,
        model: &AliasModel,
        palette: &Palette,
    ) -> Option<PlayerSkin> {
        let key = SkinKey {
            model: model_index,
            skin: 0,
            colors: texture.colors,
            upload: Some(texture.upload),
            // REND-13.15: GLQuakeWorld's look draws no glow.
            glow: None,
            class: None,
        };
        self.made(slot, key, SkinLevels::Single, || {
            model.player_texture(texture, palette)
        })
    }
}

impl Play {
    /// Play with `pics` and the fog the map's worldspawn sets (REND-10.1), with GLQuake's
    /// 640 by 480 2D layer.
    #[must_use]
    pub fn new(palette: Palette, pics: Pics, entities: &[u8]) -> Self {
        let sky = sky_parse_worldspawn(entities);
        Self {
            palette,
            pics,
            missing: BTreeSet::new(),
            models: Vec::new(),
            skins: Vec::new(),
            skin_splits: Vec::new(),
            skin_readings: Vec::new(),
            frames: Vec::new(),
            instances: Vec::new(),
            fog: FogState::new(fog_parse_worldspawn(entities)),
            water_alpha: 1.0,
            model_game: ModelGame::Quake,
            model_formats: ModelFormats::Id,
            materials: MaterialFiles::default(),
            skyfog: sky.skyfog,
            screen: DEFAULT_SCREEN,
            zfix: ModelDepth::Behind,
            style_lerp: StyleLerp::default(),
            water: LitWater::default(),
            md5_models: true,
            look: Look::default(),
            gamma: 1.0,
            contrast: 1.0,
            canvases: Canvases::default(),
            player_mip: 0,
            glows: Glows::default(),
            player_skins: PlayerSkins::default(),
            class_colors: None,
            class_models: [None; CLASS_MODELS.len()],
            extra_skins: Vec::new(),
            colors: PlayerColors::Worn,
            sky,
            skybox: None,
        }
    }

    /// Reads every model the client precached, `names` by index, through `read`: alias
    /// models and sprites as images for the renderer, `*n` as the mesh's model `n`, and any
    /// other `.bsp` as an external brush model whose instances [`Play::set_instances`] places.
    /// With [`Play::md5_models`], an `.mdl` is its MD5 model where `rank`, the search-path
    /// element a file is found in, the first 0, does not put the `.mdl` before it
    /// (REND-12.1). The models, skins and sprite frames read before are replaced, so a list
    /// read again, as a QuakeWorld client's arrives after its level loads, leaves no others.
    ///
    /// # Errors
    ///
    /// [`PlayError::Model`] for a model that cannot be read.
    pub fn load_models(
        &mut self,
        names: &[String],
        read: &dyn Fn(&str) -> Option<Vec<u8>>,
        rank: &dyn Fn(&str) -> Option<usize>,
    ) -> Result<(), PlayError> {
        self.models.clear();
        self.skins.clear();
        self.skin_splits.clear();
        self.skin_readings.clear();
        self.frames.clear();
        // H2-22.9: `R_Init` reads `gfx/player.lmp` as `playerTranslation`, and
        // `CL_ParseServerInfo` finds `player_models`.
        self.class_colors = match self.model_game {
            ModelGame::Quake => None,
            ModelGame::Hexen2 => read(CLASS_COLORS_LUMP).map(ClassColors::new),
        };
        self.class_models = CLASS_MODELS.map(|class| names.iter().position(|n| n == class));
        for name in names {
            let shading = Shading::of(name.as_str());
            let replacement = match self.md5_replacement(name, read, rank) {
                Some((md5, bytes)) => {
                    match Md5Model::read(&md5, &bytes, read, &self.palette, shading) {
                        Ok(model) => Some(model),
                        // REND-12.1: an MD5 model that does not read leaves its `.mdl`.
                        Err(_) if read(name).is_some() => None,
                        Err(error) => return Err(error.into()),
                    }
                }
                None => None,
            };
            // `*n` names the map's submodel `n` only as `Mod_LoadBrushModel` names it.
            let model = if name.starts_with('*') {
                Submodel::parse(name).map_or(Model::None, |n| Model::Submodel(n.get()))
            } else if let Some(model) = replacement {
                let first = self.skins.len();
                self.skins.extend_from_slice(model.images());
                self.skin_splits.resize(self.skins.len(), None);
                Model::Md5(model, first)
            } else if name.ends_with(".bsp") {
                Model::External
            } else {
                self.read_model(name, read, rank)?
            };
            self.models.push(model);
        }
        self.load_extra_skins(read);
        Ok(())
    }

    /// Reads a model that is a file of its own and no map. FTE goes on without one that is missing
    /// or does not read (FTEMDL-16.2), of which its client has told.
    fn read_model(
        &mut self,
        name: &str,
        read: &dyn Fn(&str) -> Option<Vec<u8>>,
        rank: &dyn Fn(&str) -> Option<usize>,
    ) -> Result<Model, PlayError> {
        let is_known = name.ends_with(".mdl") || name.ends_with(".spr");
        let bytes = match (self.model_formats, read(name)) {
            (ModelFormats::Id, _) if !is_known => return Ok(Model::None),
            (_, Some(bytes)) => bytes,
            (ModelFormats::Id, None) => {
                return Err(PlayError::Model(format!("{name}: missing")));
            }
            (ModelFormats::Fte, None) => return Ok(Model::None),
        };
        let rules = self.skin_upload().rules();
        let model = match FileKind::of(name, &bytes, self.model_formats, rules) {
            FileKind::Mdl => self.read_mdl(name, &bytes),
            FileKind::Sprite => {
                let sprite = SpriteModel::read(name, &bytes, &self.palette, self.model_formats);
                sprite.map_err(PlayError::from).map(|model| {
                    let first = self.frames.len();
                    self.frames.extend_from_slice(model.images());
                    Model::Sprite(model, first)
                })
            }
            FileKind::Animated => match AnimatedModel::read(name, &bytes, read) {
                Ok(loaded) => {
                    let files = ImageFiles {
                        read,
                        rank,
                        palette: &self.palette,
                    };
                    let (mesh, images) =
                        AnimatedMesh::new(name, loaded.model, &self.materials, files);
                    let first = self.skins.len();
                    self.skin_readings.resize(first, Reading::default());
                    for SkinImage { image, reading } in images {
                        self.skins.push(image);
                        self.skin_readings.push(reading);
                    }
                    self.skin_splits.resize(self.skins.len(), None);
                    Ok(Model::Animated(mesh, first))
                }
                Err(_) => Ok(Model::None),
            },
        };
        match self.model_formats {
            ModelFormats::Id => model,
            ModelFormats::Fte => Ok(model.unwrap_or(Model::None)),
        }
    }

    /// Reads an `.mdl`, and adds its skins.
    fn read_mdl(&mut self, name: &str, bytes: &[u8]) -> Result<Model, PlayError> {
        let model = AliasModel::read(name, bytes, &self.palette, self.skin_upload())?;
        let first = self.skins.len();
        for (image, texels) in model.images().iter().zip(model.texels()) {
            // REND-13.24: a skin with fullbright texels glows with them when they glow.
            self.skins.push(image.clone());
            self.skin_splits.push(
                self.palette
                    .fullbright_split(texels, (image.width, image.height)),
            );
        }
        Ok(Model::Alias(model, first))
    }

    /// Hexen II's `gl_extra_textures` (H2-22.10): each `gfx/skin%d.lmp` from 100 to 255 there
    /// is, read as `Draw_CachePic` reads a picture and uploaded `TEX_ALPHA`, added to the skins.
    fn load_extra_skins(&mut self, read: &dyn Fn(&str) -> Option<Vec<u8>>) {
        self.extra_skins.clear();
        match self.model_game {
            ModelGame::Quake => return,
            ModelGame::Hexen2 => {}
        }
        for n in FIRST_EXTRA_SKIN..=LAST_EXTRA_SKIN {
            let image = read(&format!("gfx/skin{n}.lmp")).and_then(|bytes| {
                // A picture of no texels is no texture; the skin it would replace stays.
                let pic = QPic::parse(&bytes)
                    .ok()
                    .filter(|pic| !pic.pixels.is_empty())?;
                Some(Image {
                    width: u32::try_from(pic.width).ok()?,
                    height: u32::try_from(pic.height).ok()?,
                    rgba: self
                        .palette
                        .skin_rgba(pic.pixels, pic.width, SkinTexels::Alpha),
                })
            });
            self.extra_skins.push(image.map(|image| {
                self.skins.push(image);
                self.skin_splits.push(None);
                self.skins.len().saturating_sub(1)
            }));
        }
    }

    /// How the models' skins are uploaded: by [`Play::model_game`]'s rules, Hexen II's with
    /// `r_wateralpha` as it is now (H2-22.7).
    const fn skin_upload(&self) -> SkinUpload {
        match self.model_game {
            ModelGame::Quake => SkinUpload::Quake,
            ModelGame::Hexen2 => SkinUpload::Hexen2 {
                water_alpha: self.water_alpha,
            },
        }
    }

    /// Reads the skybox the worldspawn names through `read` (REND-8.2); a map naming none,
    /// or one whose faces are all missing, keeps the scrolling layers.
    pub fn load_sky(&mut self, read: &dyn Fn(&str) -> Option<Vec<u8>>) {
        self.skybox = Skybox::load(&self.sky.name, read);
    }

    /// `r_replacemodels`' look for `name`'s MD5 model, `progs/x.md5mesh` for `progs/x.mdl`:
    /// its name and bytes when it is found and the `.mdl` is not found on an earlier
    /// search-path element ("Ignoring %s from lower priority path"), with [`Play::md5_models`] on
    /// (REND-12.1).
    fn md5_replacement(
        &self,
        name: &str,
        read: &dyn Fn(&str) -> Option<Vec<u8>>,
        rank: &dyn Fn(&str) -> Option<usize>,
    ) -> Option<(String, Vec<u8>)> {
        let stem = name.strip_suffix(".mdl").filter(|_| self.md5_models)?;
        let md5 = format!("{stem}.md5mesh");
        let found = rank(&md5)?;
        if rank(name).is_some_and(|mdl| mdl < found) {
            return None;
        }
        let bytes = read(&md5)?;
        Some((md5, bytes))
    }

    /// `R2D_SafeCachePic`: adds the picture `path`, as the files that `read` reads have it in one
    /// of the usual formats, unless it is there. One that has no file is not looked for again.
    /// Whether it was added, and the map needs a new renderer.
    pub fn add_picture(&mut self, path: &str, read: &dyn Fn(&str) -> Option<Vec<u8>>) -> bool {
        if self.pics.get(path).is_some() || self.missing.contains(path) {
            return false;
        }
        let known = PictureFormat::of_extension;
        let stem = path
            .rsplit_once('.')
            .filter(|(_, ext)| ext.eq_ignore_ascii_case("lmp") || known(ext).is_some())
            .map_or(path, |(stem, _)| stem);
        let Some(image) = self.palette.load_image(stem, read) else {
            self.missing.insert(path.to_owned());
            return false;
        };
        self.pics.add(path, image);
        true
    }

    /// The palette its skins and pictures are read through.
    #[must_use]
    pub const fn palette(&self) -> &Palette {
        &self.palette
    }

    /// The external brush models placed: each entity and its mesh's model, in place of the
    /// last, for a mesh made again (BRIDGE-4.17).
    pub fn set_instances(&mut self, instances: Vec<(EntitySlot, usize)>) {
        self.instances = instances;
    }

    /// The images the renderer is made with.
    #[must_use]
    pub fn assets(&self) -> Assets<'_> {
        Assets {
            skins: &self.skins,
            skin_splits: &self.skin_splits,
            skin_readings: &self.skin_readings,
            frames: &self.frames,
            pics: self.pics.images(),
            conchars: self.pics.get(CONCHARS).map(|(index, _)| index),
            net_graph: self.pics.get(NET_GRAPH).map(|(index, _)| index),
            skybox: self.skybox.as_ref(),
        }
    }

    /// One frame: `scene` and `hud` as the renderer draws them on an image `aspect` wide per
    /// unit of height, the alias models lit from `bsp`, and `mesh` relit for the frame's
    /// styles and dynamic lights (REND-5.5, REND-7).
    #[must_use]
    #[expect(
        clippy::too_many_lines,
        reason = "R_DrawEntitiesOnList, R_DrawViewModel and the 2D layer in R_RenderView's order, read as one"
    )]
    pub fn frame(
        &mut self,
        scene: &Scene,
        hud: &Hud,
        bsp: &Bsp<'_>,
        mesh: &mut MapMesh,
        aspect: f32,
    ) -> MapCallback {
        let styles = LightStyles::of_scene(scene, self.style_lerp);
        let lightmap = mesh.relight_with(&styles, &scene.lights);
        let refdef = &scene.view;
        // VIEW-6.8, VIEW-6.9: GLQuake's look draws `lcd_x`'s two views on alternate rows;
        // QuakeSpasm's has "`//johnfitz -- removed lcd code`", and uHexen2's no `lcd_x`
        // (H2-28.4).
        let stereo = match self.look {
            Look::GlQuake => scene.stereo,
            Look::QuakeSpasm | Look::Hexen2 => None,
        };
        let (origin, angles) = stereo.map_or((refdef.origin, refdef.angles), |both| {
            (both.even.origin, both.even.angles)
        });
        let eye_at = |origin, angles| {
            let (forward, right, up) = angle_vectors(angles);
            Eye {
                origin,
                forward,
                right,
                up,
            }
        };
        let eye = eye_at(origin, angles);
        let mut models = ModelFrame::default();
        let mut sprite_list = Vec::new();
        let mut glow_list = Vec::new();
        let mut placements: Vec<Option<ModelPlacement>> = vec![None; mesh.models.len()];
        if let Some(world) = placements.first_mut() {
            *world = Some(ModelPlacement::WORLD);
        }
        let mut player_skins = Vec::new();
        let scale = |style| styles.scale(style);
        let scales = |style| styles.scales(style);
        let (look, surfaces) = (self.look, mesh.surfaces);
        // The light an alias or MD5 model is drawn in at `origin`: GLQuake's (REND-4.10,
        // REND-4.11), QuakeSpasm's (REND-13.20, REND-13.21) or uHexen2's RGBA build's (H2-28.6),
        // found at the model's middle, "`adjust_origin[2] += (e->model->mins[2] +
        // e->model->maxs[2]) / 2;`", or at the view model's origin.
        let light = |drawn: &Model, origin: Vec3, kind| match look {
            Look::GlQuake => AliasLight::Ambient(entity_light(
                qs_client::light_point(bsp, &scale, origin),
                kind,
                origin,
                &scene.lights,
            )),
            Look::QuakeSpasm => {
                let (top, shading) = drawn.lit_as();
                let color = LightColor::for_model((bsp, &mesh.lightdata), &scales, origin, top);
                shading.color(color, kind, origin, &scene.lights, surfaces)
            }
            Look::Hexen2 => {
                let mut point = origin;
                if kind != AliasKind::ViewModel {
                    point[Axis::Z] += drawn.middle();
                }
                let color = LightColor::uhexen2_at(bsp, &mesh.lightdata, &scales, point);
                AliasLight::uhexen2(color, kind, origin, &scene.lights)
            }
        };
        // H2-22.1: Hexen II's light given rather than found, in the look's form: the
        // luminance build's `shadelight`, or the RGBA build's `lightcolor`, each over 200.
        let given = |value: f32| match look {
            Look::GlQuake => AliasLight::Absolute(value),
            Look::QuakeSpasm | Look::Hexen2 => AliasLight::Color {
                rgb: [value / SHADE_SCALE; AXES],
                overbright: Overbright::Plain,
            },
        };
        let style = |s: u8| styles.value(s);
        let water_alpha = self.water_alpha;
        let (colors, palette, skin_splits) = (self.colors, &self.palette, &self.skin_splits);
        let alias_of = |drawn: &Model, entity: &SceneEntity, kind: AliasKind| {
            let looks = entity.looks.map(Looks);
            let rotates = drawn.rotation();
            let at = (entity.origin, scene.time);
            let paint = entity.paint;
            let light = match paint.glare {
                Glare::Full => AliasLight::Full,
                Glare::Lit => looks
                    .and_then(|l| l.light(rotates, at, style))
                    .map_or_else(|| light(drawn, entity.origin, kind), given)
                    .tinted(paint.tint),
            };
            let [red, green, blue] = looks.map_or([1.0; AXES], |l| palette.tint(l.0.colorshade));
            let [r, g, b] = paint.tint;
            AliasEntity {
                origin: entity.origin,
                angles: entity.angles,
                frame: index_of(entity.frame),
                skin: index_of(entity.skin),
                light,
                blend: entity.poses,
                kind,
                alpha: entity.alpha.decode() * looks.map_or(1.0, |l| l.alpha(water_alpha)),
                scale: entity.scale.decode(),
                stretch: looks.map_or(Stretch::NONE, |l| l.stretch(rotates, at)),
                tint: [red * r, green * g, blue * b],
                skin_blend: looks.map_or(SkinBlend::Entity, |_| SkinBlend::Texture),
                turn: match (looks, drawn.facing()) {
                    (None, _) => Turn::Quake,
                    (Some(_), Facing::Entity) => Turn::Hexen2,
                    (Some(_), Facing::View) => Turn::facing(eye.origin, entity.origin),
                },
                rows: colors.rows(scene, entity),
                mixing: paint.mixing,
            }
        };
        // REND-13.23: `fb = paliashdr->fbtextures[skinnum][anim]` stays when `tx` becomes the
        // player's texture.
        let glow_of = |draws: &[AliasDraw]| {
            let skin = draws.last().map(|draw| draw.skin);
            skin.filter(|&n| skin_splits.get(n).is_some_and(Option::is_some))
        };
        let painted = |entity: &SceneEntity, colors: i32, draws: &[AliasDraw]| SkinKey {
            model: entity.model.get(),
            skin: index_of(entity.skin),
            colors,
            upload: None,
            glow: glow_of(draws),
            class: None,
        };
        // R_DrawEntitiesOnList: the alias and brush models, then the sprites.
        for entity in scene.entities.iter().chain(&scene.statics) {
            match self.models.get(entity.model.get()) {
                Some(drawn @ (Model::Alias(..) | Model::Md5(..) | Model::Animated(..))) => {
                    // REND-14.2: "if (entalpha == 0) goto cleanup".
                    let alpha = entity.alpha.decode();
                    if alpha == 0.0 {
                        continue;
                    }
                    let player = entity.entity.player(scene.maxclients);
                    // H2-22.1: Hexen II gives no entity a floor.
                    let looks = entity.looks.map(Looks);
                    let kind = if player.is_some() && looks.is_none() {
                        AliasKind::Player
                    } else {
                        AliasKind::Other
                    };
                    let alias = alias_of(drawn, entity, kind);
                    drawn.draw_alias(
                        &alias,
                        entity.animation.as_ref(),
                        (scene.time, &eye, palette),
                        &mut models,
                    );
                    if let Model::Animated(..) = drawn {
                        continue;
                    }
                    // H2-22.10: "`GL_Bind(gl_extra_textures[skinnum - 100])`".
                    let extra = alias
                        .skin
                        .checked_sub(FIRST_EXTRA_SKIN)
                        .and_then(|n| self.extra_skins.get(n).copied().flatten());
                    if let (Some(extra), Some(draw)) = (extra, models.draws.last_mut()) {
                        draw.skin = extra;
                    }
                    let Model::Alias(model, _) = drawn else {
                        continue;
                    };
                    // H2-22.11: `R_DrawAllGlows` over the alias entities on the list.
                    if let Some(glow) = model.glow() {
                        let at = GlowAt {
                            origin: entity.origin,
                            yaw: entity.angles[1],
                            rotates: drawn.rotation(),
                            time: scene.time,
                        };
                        glow_list.push((glow, at));
                    }
                    // REND-4.14: "`&& !gl_nocolors.value`".
                    let worn = match &scene.wearing {
                        _ if colors == PlayerColors::Off => None,
                        // FTENET-10.2: colours that the server gives take the place of both.
                        _ if let Some(given) = entity.paint.colors => {
                            let key = painted(entity, given, &models.draws);
                            self.player_skins.paint(key, model, palette)
                        }
                        // REND-4.13: a player wearing colours is drawn with its slot's skin.
                        Wearing::Colors => player
                            .filter(|&s| entity.colormap != 0 && s < QUAKE_PLAYER_SKINS)
                            .and_then(|slot| {
                                let colors = scene.colors.get(slot).copied().unwrap_or(0);
                                let key = painted(entity, colors, &models.draws);
                                self.player_skins.wear(slot, key, model, &self.palette)
                            }),
                        // QW-25.7: the entity of a player's colormap wears its texture.
                        Wearing::Textures(textures) => usize::try_from(entity.colormap)
                            .ok()
                            .and_then(|c| c.checked_sub(1))
                            .and_then(|slot| {
                                let texture = textures.get(slot)?.as_ref()?;
                                self.player_skins.wear_texture(
                                    slot,
                                    entity.model.get(),
                                    texture,
                                    model,
                                    &self.palette,
                                )
                            }),
                        // H2-22.9: a player on a class model wears its class's colours.
                        Wearing::Classes(classes) => player
                            .filter(|_| {
                                entity.colormap != 0
                                    && self.class_models.contains(&Some(entity.model.get()))
                            })
                            .and_then(|slot| {
                                let skin = (*classes.get(slot)?)?;
                                let colors = scene.colors.get(slot).copied().unwrap_or(0);
                                let mip = self.player_mip;
                                let key = SkinKey {
                                    model: entity.model.get(),
                                    skin: 0,
                                    colors,
                                    upload: None,
                                    glow: None,
                                    class: Some(ClassKey { skin, mip }),
                                };
                                let table =
                                    self.class_colors.as_ref()?.table(skin.class, colors)?;
                                let texels = usize::from(skin.texels)
                                    .checked_sub(1)
                                    .and_then(|class| *self.class_models.get(class)?)
                                    .and_then(|n| match self.models.get(n) {
                                        Some(Model::Alias(texels, _)) => Some(texels.base_texels()),
                                        _ => None,
                                    })
                                    .unwrap_or_default();
                                let palette = &self.palette;
                                self.player_skins.made(slot, key, SkinLevels::Single, || {
                                    model.class_texture(texels, &table, mip, palette)
                                })
                            }),
                    };
                    if let (Some(skin), Some(draw)) = (worn, models.draws.last_mut()) {
                        draw.skin = self.skins.len().saturating_add(skin.slot.get());
                        player_skins.push(skin);
                    }
                }
                Some(Model::Sprite(model, first)) => {
                    let sprite = SpriteEntity {
                        origin: entity.origin,
                        angles: entity.angles,
                        frame: entity.frame,
                        syncbase: entity.syncbase,
                        scale: entity.scale,
                    };
                    let looks = entity.looks.map(Looks);
                    let pass = match (entity.paint.mixing, looks) {
                        (Mixing::Added, _) => SpritePass::Added,
                        (Mixing::Through, _) | (Mixing::Over, Some(_)) => SpritePass::Blended,
                        (Mixing::Over, None) if model.is_oriented() => SpritePass::Decal,
                        (Mixing::Over, None) => SpritePass::Opaque,
                    };
                    let alpha = match entity.paint.mixing {
                        Mixing::Over => 1.0,
                        Mixing::Through | Mixing::Added => entity.alpha.decode(),
                    };
                    let alpha = alpha * looks.map_or(1.0, |l| l.alpha(water_alpha));
                    sprite_list.push((model, *first, sprite, (pass, alpha)));
                }
                Some(Model::Submodel(n)) => {
                    self.place(&mut placements, *n, entity);
                }
                Some(Model::External) => {
                    if let Some(&(_, n)) = self.instances.iter().find(|(e, _)| *e == entity.entity)
                    {
                        self.place(&mut placements, n, entity);
                    }
                }
                Some(Model::None) | None => {}
            }
        }
        // The sprites, each facing `eye` (REND-11.2); Hexen II's far to near, its
        // `transCompare` over the squared distance (H2-22.4).
        let sprites_for = |eye: &Eye| {
            let mut sprites = SpriteFrame::default();
            let mut ordered: Vec<_> = sprite_list.iter().collect();
            // Quake's sprites first, in their order; then those that are blended, the farthest
            // first.
            let far = |(.., s, (pass, _)): &&(_, _, SpriteEntity, (SpritePass, f32))| {
                let away = s.origin - eye.origin;
                match pass.entity_pass() {
                    EntityPass::Opaque => None,
                    EntityPass::Alpha => Some(-away.dot(away)),
                }
            };
            ordered.sort_by(|a, b| match (far(a), far(b)) {
                (Some(a), Some(b)) => a.total_cmp(&b),
                (a, b) => a.is_some().cmp(&b.is_some()),
            });
            for (model, first, sprite, (pass, alpha)) in ordered {
                let start = sprites.vertices.len();
                if let Some(image) = model.draw(sprite, scene.time, eye, &mut sprites.vertices) {
                    for vertex in sprites.vertices.iter_mut().skip(start) {
                        vertex.alpha = *alpha;
                    }
                    sprites.draws.push(SpriteDraw {
                        image: first.saturating_add(image),
                        first: u32_of(start),
                        count: u32_of(sprites.vertices.len().saturating_sub(start)),
                        pass: *pass,
                    });
                }
            }
            let letters = |n: usize| scene.lightstyles.get(n).map(Vec::as_slice);
            for &(glow, at) in &glow_list {
                glow.triangles(at, eye, (self.glows, &letters), &mut sprites.glows);
            }
            sprites
        };
        // R_DrawViewModel (REND-4.11).
        let mut weapon = ModelFrame::default();
        if let Some(drawn @ (Model::Alias(..) | Model::Md5(..) | Model::Animated(..))) =
            self.models.get(refdef.weapon.model.get())
        {
            let looks = scene.weapon_looks.map(Looks);
            let rotates = drawn.rotation();
            let origin = refdef.weapon.origin;
            let at = (origin, scene.time);
            // H2-22.5: Hexen II's view model takes the light at it, at least 24, and the
            // dynamic lights, uncapped, unless its draw flags give one.
            let found = || match look {
                Look::GlQuake if looks.is_some() => AliasLight::Absolute(entity_light(
                    qs_client::light_point(bsp, &scale, refdef.weapon.origin),
                    AliasKind::ViewModel,
                    origin,
                    &scene.lights,
                )),
                Look::GlQuake | Look::QuakeSpasm | Look::Hexen2 => {
                    light(drawn, origin, AliasKind::ViewModel)
                }
            };
            let alias = AliasEntity {
                origin,
                angles: refdef.weapon.angles,
                frame: index_of(refdef.weapon.frame),
                skin: 0,
                light: looks
                    .and_then(|l| l.light(rotates, at, style))
                    .map_or_else(found, given),
                blend: scene.weapon_poses,
                kind: AliasKind::ViewModel,
                alpha: scene.weapon_alpha.decode() * looks.map_or(1.0, |l| l.alpha(water_alpha)),
                scale: 1.0,
                stretch: looks.map_or(Stretch::NONE, |l| l.stretch(rotates, at)),
                tint: looks.map_or([1.0; AXES], |l| self.palette.tint(l.0.colorshade)),
                skin_blend: looks.map_or(SkinBlend::Entity, |_| SkinBlend::Texture),
                turn: looks.map_or(Turn::Quake, |_| Turn::Hexen2),
                rows: PlayerRows::USUAL,
                mixing: Mixing::Over,
            };
            if alias.alpha != 0.0 {
                let at = (scene.time, &eye, &self.palette);
                drawn.draw_alias(&alias, scene.weapon_animation.as_ref(), at, &mut weapon);
            }
        }
        // FTENET-10.2: what the server puts in the player's hand.
        for entity in &scene.held {
            let model = self.models.get(entity.model.get());
            let Some(drawn) = model.filter(|_| entity.alpha.decode() != 0.0) else {
                continue;
            };
            let alias = alias_of(drawn, entity, AliasKind::ViewModel);
            let at = (scene.time, &eye, palette);
            drawn.draw_alias(&alias, entity.animation.as_ref(), at, &mut weapon);
            if let (Model::Alias(model, _), PlayerColors::Worn, Some(given)) =
                (drawn, colors, entity.paint.colors)
                && let Some(skin) =
                    self.player_skins
                        .paint(painted(entity, given, &weapon.draws), model, palette)
                && let Some(draw) = weapon.draws.last_mut()
            {
                draw.skin = self.skins.len().saturating_add(skin.slot.get());
                player_skins.push(skin);
            }
        }
        // FTEMAT-8.3: what is drawn first is said by the materials, and is otherwise as it came.
        models.draws.sort_by_key(|draw| draw.sort);
        weapon.draws.sort_by_key(|draw| draw.sort);
        let screen = self.screen.map(f32_of_i32);
        let mut flat = FlatFrame::default();
        // R_PolyBlend: `if (!v_blend[3]) return`.
        let [_, _, _, blend_alpha] = scene.blend;
        if blend_alpha != 0.0 {
            flat.quad(
                None,
                FlatBlend::Blended,
                [0.0, 0.0],
                screen,
                [[0.0, 0.0], [1.0, 1.0]],
                scene.blend,
            );
        }
        self.draw_hud(hud, &mut flat);
        // VIEW-6.4, VIEW-6.6: the 3D view in its rectangle, `MYgluPerspective (r_refdef.fov_y,
        // screenaspect, 4, 4096)` with "`screenaspect = (float)r_refdef.vrect.width /
        // r_refdef.vrect.height`".
        let vrect = self.view_rect(hud);
        let rect_aspect = {
            let [_, _, w, h] = vrect.map(f32_of_i32);
            let [screen_w, screen_h] = screen;
            let across = w * screen_h;
            let down = h * screen_w;
            if down > 0.0 {
                aspect * across / down
            } else {
                aspect
            }
        };
        let fov_x = mesh
            .look
            .fov_x(refdef.fov_x, aspect, self.canvases.fov_adapt);
        let view_from = |origin, angles, rows| {
            let mut view = View::new(
                // REND-3.4, REND-13.6: `fov` across (VIEW-6.1), widened as QuakeSpasm's
                // `fov_adapt` widens it for the screen, "`AdaptFovx(scr_fov.value, vid.width,
                // vid.height)`". VIEW-6.9: each of two views keeps the projection.
                Camera::clip_from_view(origin, angles, fov_x, rect_aspect),
                origin,
                scene.time,
            );
            view.fog = self.fog.at(scene.time);
            view.water_alpha = self.water_alpha;
            view.skyfog = self.skyfog;
            view.screen = screen;
            view.gamma = self.look.frame_gamma(self.gamma);
            view.contrast = self.look.frame_contrast(self.contrast);
            view.water = self.water;
            view.rect = Some(ViewRect {
                vrect,
                screen: self.screen,
                // H2-28.4: uHexen2's `R_SetupGL` is GLQuake's.
                setup: match self.look {
                    Look::GlQuake | Look::Hexen2 => ViewSetup::GlQuake,
                    Look::QuakeSpasm => ViewSetup::QuakeSpasm,
                },
            });
            view.rows = rows;
            view
        };
        let first_rows = match stereo {
            Some(_) => Rows::Even,
            None => Rows::All,
        };
        let second = stereo.map(|both| {
            let eye = eye_at(both.odd.origin, both.odd.angles);
            SecondView {
                view: view_from(both.odd.origin, both.odd.angles, Rows::Odd),
                sprites: sprites_for(&eye),
                particles: self.palette.particle_triangles(
                    &scene.particles,
                    scene.particle_texture,
                    &eye,
                ),
            }
        });
        MapCallback {
            view: view_from(origin, angles, first_rows),
            models,
            weapon,
            sprites: sprites_for(&eye),
            particles: ParticleFrame {
                vertices: self.palette.particle_triangles(
                    &scene.particles,
                    scene.particle_texture,
                    &eye,
                ),
                texture: scene.particle_texture,
            },
            flat,
            placements,
            lightmap,
            player_skins,
            second,
        }
    }

    /// A brush model at its entity (REND-1.9), its depth as the z-fix says (REND-1.16).
    fn place(&self, placements: &mut [Option<ModelPlacement>], n: usize, entity: &SceneEntity) {
        let Some(slot) = placements.get_mut(n) else {
            return;
        };
        let placed = Placement {
            model: n,
            origin: entity.origin,
            angles: entity.angles,
        };
        // REND-14.3: `R_RotateForEntity`'s scale, after the turn: the matrix's axes.
        let scale = entity.scale.decode();
        let mut matrix = placed.matrix();
        for column in matrix.iter_mut().take(AXES) {
            for value in column.iter_mut().take(AXES) {
                *value *= scale;
            }
        }
        // REND-14.2: the entity's alpha, unless it is the default; H2-22.14: Hexen II's from
        // its draw flags, and its light.
        let looks = entity.looks.map(Looks);
        let alpha = match looks {
            Some(looks) => looks.brush_alpha(self.water_alpha),
            None => (entity.alpha != EntAlpha::DEFAULT).then(|| entity.alpha.decode()),
        };
        *slot = Some(ModelPlacement {
            matrix,
            depth: self.zfix,
            alpha,
            light: looks.and_then(Looks::brush_light),
        });
    }

    /// The status bar, the overlay and the centre print as quads (HUD-1 to HUD-3), after the
    /// crosshair, which `SCR_UpdateScreen` draws first (VIEW-6.3).
    fn draw_hud(&self, hud: &Hud, flat: &mut FlatFrame) {
        self.tile_clear(hud, flat);
        // HUD-1: the bar is centred on a screen wider than it, but across it in deathmatch;
        // QuakeWorld's is placed on the screen itself (QW-16.1).
        let width = match hud.bar_layout {
            BarLayout::Centred => BarWidth::Centred,
            BarLayout::Across | BarLayout::QuakeWorld(_) | BarLayout::Hexen2 => BarWidth::Screen,
        };
        // QW-17.1: "`if (r_netgraph.value) R_NetGraph ();`" after `SCR_TileClear`.
        for placed in &hud.net_graph {
            let canvas = self.canvas(placed.anchor, width);
            let first = flat.vertices.len();
            self.draw_item(&placed.item, canvas, flat);
            canvas.place(flat.vertices.get_mut(first..).unwrap_or_default());
        }
        self.draw_crosshair(hud, flat);
        // QuakeSpasm's `Sbar_Draw`: "`if (cl.intermission) return; //johnfitz -- never draw
        // sbar during intermission`" (VIEW-6.7).
        let hidden = match self.look {
            Look::QuakeSpasm => match hud.bar_layout {
                BarLayout::Centred | BarLayout::Across => {
                    matches!(hud.view_size, ViewSize::Intermission(_))
                }
                BarLayout::QuakeWorld(_) | BarLayout::Hexen2 => false,
            },
            Look::GlQuake | Look::Hexen2 => false,
        };
        let bar = if hidden { &[][..] } else { hud.bar.as_slice() };
        self.draw_screen_pics(hud, flat);
        // `SCR_CheckDrawCenterString` after the finale's overlay and before `Sbar_Draw`; then
        // `SCR_DrawConsole`, on QuakeSpasm's console canvas (REND-13.10), and `M_Draw` (CON-3).
        let items = hud
            .overlay
            .iter()
            .chain(&hud.center)
            .chain(bar)
            .map(|placed| (self.canvas(placed.anchor, width), &placed.item));
        for (canvas, item) in items {
            let first = flat.vertices.len();
            self.draw_item(item, canvas, flat);
            canvas.place(flat.vertices.get_mut(first..).unwrap_or_default());
        }
        self.draw_corner(hud, flat);
        let console = hud.console.iter().map(|placed| match placed.anchor {
            Anchor::Screen => (self.console_canvas(), &placed.item),
            Anchor::Bar | Anchor::Centered | Anchor::Top => {
                (self.canvas(placed.anchor, width), &placed.item)
            }
        });
        let menu = hud
            .menu
            .iter()
            .map(|placed| (self.canvas(placed.anchor, width), &placed.item));
        for (canvas, item) in console.chain(menu) {
            let first = flat.vertices.len();
            self.draw_item(item, canvas, flat);
            canvas.place(flat.vertices.get_mut(first..).unwrap_or_default());
        }
    }

    /// The pictures `SCR_UpdateScreen` draws after the crosshair (VIEW-7.3 to VIEW-7.6):
    /// `net` 64 right of the view rectangle's corner and `turtle` at it; QuakeWorld's rate
    /// "`x = vid.width - strlen(st) * 8 - 8; y = vid.height - sb_lines - 8;`"; and
    /// `gfx/pause.lmp`, GLQuake's "`(vid.width - pic->width)/2, (vid.height - 48 -
    /// pic->height)/2`", QuakeSpasm's on its menu canvas at "`(320 - pic->width)/2, (240 - 48 -
    /// pic->height)/2`"; `gfx/loading.lmp` where the pause is (VIEW-7.7).
    fn draw_screen_pics(&self, hud: &Hud, flat: &mut FlatFrame) {
        let [vx, vy, _, _] = self.view_rect(hud);
        let [width, height] = self.screen;
        for pic in &hud.screen {
            let (anchor, items) = match *pic {
                ScreenPic::Net => (
                    Anchor::Screen,
                    vec![HudItem::Pic {
                        name: NET.to_owned(),
                        x: vx.saturating_add(NET_X),
                        y: vy,
                    }],
                ),
                ScreenPic::Turtle => (
                    Anchor::Screen,
                    vec![HudItem::Pic {
                        name: TURTLE.to_owned(),
                        x: vx,
                        y: vy,
                    }],
                ),
                ScreenPic::Fps(fps) => {
                    let text = format!("{fps:3} FPS");
                    let columns = i32::try_from(text.len()).unwrap_or(0);
                    let x = width
                        .saturating_sub(columns.saturating_mul(CHAR_COLUMN))
                        .saturating_sub(CHAR_COLUMN);
                    let y = height
                        .saturating_sub(self.bar_lines(hud))
                        .saturating_sub(CHAR_COLUMN);
                    let chars = text
                        .bytes()
                        .zip((0..).map(|n: i32| x.saturating_add(n.saturating_mul(CHAR_COLUMN))))
                        .map(|(ch, x)| HudItem::Char { x, y, ch })
                        .collect();
                    (Anchor::Screen, chars)
                }
                // Drawn after the bar, on their own canvas (`Play::draw_corner`).
                ScreenPic::FrameRate(..) | ScreenPic::Clock(..) | ScreenPic::DevStats(_) => {
                    continue;
                }
                ScreenPic::Pause | ScreenPic::Loading => {
                    let path = match *pic {
                        ScreenPic::Loading => LOADING,
                        ScreenPic::Net
                        | ScreenPic::Turtle
                        | ScreenPic::Fps(_)
                        | ScreenPic::Pause
                        | ScreenPic::FrameRate(..)
                        | ScreenPic::Clock(..)
                        | ScreenPic::DevStats(_) => PAUSE,
                    };
                    let Some((_, image)) = self.pics.get(path) else {
                        continue;
                    };
                    let [w, h] = [image.width, image.height].map(|n| i32::try_from(n).unwrap_or(0));
                    let (anchor, [area_w, area_h]) = match self.look {
                        Look::GlQuake | Look::Hexen2 => (Anchor::Screen, [width, height]),
                        Look::QuakeSpasm => (Anchor::Centered, [BAR_WIDTH, PAUSE_MENU_HEIGHT]),
                    };
                    let x = area_w.saturating_sub(w).checked_div(2).unwrap_or(0);
                    let y = area_h
                        .saturating_sub(PAUSE_RAISE)
                        .saturating_sub(h)
                        .checked_div(2)
                        .unwrap_or(0);
                    (
                        anchor,
                        vec![HudItem::Lmp {
                            path: path.to_owned(),
                            x: LmpX::At(x),
                            y,
                        }],
                    )
                }
            };
            let canvas = self.canvas(anchor, BarWidth::Centred);
            let first = flat.vertices.len();
            for item in &items {
                self.draw_item(item, canvas, flat);
            }
            canvas.place(flat.vertices.get_mut(first..).unwrap_or_default());
        }
    }

    /// `SCR_CalcRefdef`'s view rectangle for `size` on the 2D layer, in the look (VIEW-6.4).
    fn view_rect(&self, hud: &Hud) -> [i32; 4] {
        self.look
            .view_rect(self.screen, (hud.view_size, hud.bar_layout), &self.canvases)
    }

    /// `SCR_CalcRefdef`'s `sb_lines` for `size`, in the look (VIEW-6.4, REND-13.10).
    fn bar_lines(&self, hud: &Hud) -> i32 {
        self.look.bar_lines(
            (hud.view_size, hud.bar_layout),
            self.screen[0],
            &self.canvases,
        )
    }

    /// QuakeSpasm's `SCR_DrawDevStats`, `SCR_DrawFPS` and `SCR_DrawClock` after `Sbar_Draw`
    /// (VIEW-7.8, VIEW-7.9), each on a 320 by 200 canvas of the console's scale, "`s =
    /// (float)glwidth/vid.conwidth; //use console scale`": the counts on "`CANVAS_BOTTOMLEFT`",
    /// "`glViewport (glx, gly, 320*s, 200*s);`", the rate and the clock on
    /// "`CANVAS_BOTTOMRIGHT`", "`glViewport (glx+glwidth-320*s, gly, 320*s, 200*s);`". The
    /// rate "`%4.0f fps`" at "`x = 320 - (strlen(st)<<3); y = 200 - 8;`", a line higher with a
    /// clock; the clock "`%i:%i%i`" at "`320 - (strlen(str)<<3), 200 - 8`".
    fn draw_corner(&self, hud: &Hud, flat: &mut FlatFrame) {
        let [width, height] = self.screen;
        let [con_width, _] = self.canvases.console(self.screen);
        let s = f32_of_i32(width) / f32_of_i32(con_width.max(1));
        let [across, down] = [BAR_WIDTH, MENU_HEIGHT].map(|n| truncate(f32_of_i32(n) * s));
        let corner = |left: f32| Canvas {
            origin: [left, f32_of_i32(height.saturating_sub(down))],
            scale: [
                f32_of_i32(across) / f32_of_i32(BAR_WIDTH),
                f32_of_i32(down) / f32_of_i32(MENU_HEIGHT),
            ],
            width: BAR_WIDTH,
            char_top: 0,
        };
        let right = corner(f32_of_i32(truncate(
            f32_of_i32(width) - f32_of_i32(BAR_WIDTH) * s,
        )));
        for pic in &hud.screen {
            let (text, y) = match *pic {
                ScreenPic::DevStats(stats) => {
                    self.draw_dev_stats(&stats, corner(0.0), flat);
                    continue;
                }
                ScreenPic::FrameRate(rate, row) => (
                    format!("{rate:4.0} fps"),
                    match row {
                        Row::Bottom => MENU_HEIGHT.saturating_sub(CHAR_COLUMN),
                        Row::AboveClock => MENU_HEIGHT.saturating_sub(CHAR_COLUMN << 1),
                    },
                ),
                ScreenPic::Clock(minutes, seconds) => (
                    format!(
                        "{minutes}:{}{}",
                        seconds.wrapping_div(DECIMAL),
                        seconds.wrapping_rem(DECIMAL)
                    ),
                    MENU_HEIGHT.saturating_sub(CHAR_COLUMN),
                ),
                ScreenPic::Net
                | ScreenPic::Fps(_)
                | ScreenPic::Turtle
                | ScreenPic::Pause
                | ScreenPic::Loading => continue,
            };
            let columns = i32::try_from(text.len()).unwrap_or(0);
            let x = BAR_WIDTH.saturating_sub(columns.saturating_mul(CHAR_COLUMN));
            self.draw_text(&text, [x, y], right, flat);
        }
    }

    /// `SCR_DrawDevStats` on its canvas (VIEW-7.9): "`Draw_Fill (x, y*8, 19*8, 9*8, 0, 0.5);
    /// //dark rectangle`" from line "`y = 25-9`", then a line of text each, the heading, the
    /// rule and "`%4i %4i`" of each count and its peak.
    fn draw_dev_stats(&self, stats: &DevStats, canvas: Canvas, flat: &mut FlatFrame) {
        let top = DEV_STATS_LINES.saturating_sub(DEV_STATS_ROWS);
        let first = flat.vertices.len();
        let [r, g, b, _] = self.palette.rgba(0);
        flat.quad(
            None,
            FlatBlend::Blended,
            [0.0, f32_of_i32(top.saturating_mul(CHAR_COLUMN))],
            [
                DEV_STATS_COLUMNS.saturating_mul(CHAR_COLUMN),
                DEV_STATS_ROWS.saturating_mul(CHAR_COLUMN),
            ]
            .map(f32_of_i32),
            [[0.0, 0.0], [1.0, 1.0]],
            [
                f32::from(r) / f32::from(CHANNEL_MAX),
                f32::from(g) / f32::from(CHANNEL_MAX),
                f32::from(b) / f32::from(CHANNEL_MAX),
                DEV_STATS_ALPHA,
            ],
        );
        canvas.place(flat.vertices.get_mut(first..).unwrap_or_default());
        let mut lines = vec![
            "devstats |Curr Peak".to_owned(),
            "---------+---------".to_owned(),
        ];
        for stat in DevStat::ALL {
            lines.push(format!(
                "{}|{:4} {:4}",
                stat.label(),
                stats.current.get(stat),
                stats.peak.get(stat)
            ));
        }
        for (line, row) in lines.iter().zip(top..) {
            self.draw_text(line, [0, row.saturating_mul(CHAR_COLUMN)], canvas, flat);
        }
    }

    /// `Draw_String`'s characters of `text` from `[x, y]` on `canvas`.
    fn draw_text(&self, text: &str, [x, y]: [i32; 2], canvas: Canvas, flat: &mut FlatFrame) {
        let first = flat.vertices.len();
        for (ch, x) in text
            .bytes()
            .zip((0..).map(|n: i32| x.saturating_add(n.saturating_mul(CHAR_COLUMN))))
        {
            self.draw_item(&HudItem::Char { x, y, ch }, canvas, flat);
        }
        canvas.place(flat.vertices.get_mut(first..).unwrap_or_default());
    }

    /// The backtile around the view rectangle and behind the bar (VIEW-6.7): `SCR_TileClear`
    /// left and right of a view narrower than the screen and above and below a lower one,
    /// above `sb_lines`, as each look's source writes the rectangles; then GLQuake's
    /// `Sbar_Draw`, "`if (sb_lines && vid.width > 320) Draw_TileClear (0, vid.height -
    /// sb_lines, vid.width, sb_lines);`", under a status bar it draws.
    fn tile_clear(&self, hud: &Hud, flat: &mut FlatFrame) {
        let Some((pic, _)) = self.pics.get(BACKTILE) else {
            return;
        };
        let [width, height] = self.screen;
        let [x, y, w, h] = self.view_rect(hud);
        let sb_lines = self.bar_lines(hud);
        let above_bar = height.saturating_sub(sb_lines);
        let mut rects = Vec::new();
        // H2-23.9: Hexen II's `SCR_TileClear` on a screen wider than 320 tiles the sides, and
        // the rows above and below the view, to the screen's foot, under its bar too, and the
        // row above even when the view starts at the top.
        let hexen2_wide = match hud.bar_layout {
            BarLayout::Hexen2 => width > BAR_WIDTH,
            BarLayout::Centred | BarLayout::Across | BarLayout::QuakeWorld(_) => false,
        };
        let foot = if hexen2_wide { height } else { above_bar };
        if x > 0 {
            rects.push([0, 0, x, foot]);
            let right = x.saturating_add(w);
            rects.push(match self.look {
                // "`vid.width - r_refdef.vrect.x + r_refdef.vrect.width`", uHexen2's too
                // (H2-28.4).
                Look::GlQuake | Look::Hexen2 => {
                    [right, 0, width.saturating_sub(x).saturating_add(w), foot]
                }
                // "`also fixed the dimentions of right and top panels`".
                Look::QuakeSpasm => [right, 0, width.saturating_sub(right), foot],
            });
        }
        if y > 0 || hexen2_wide {
            rects.push(match self.look {
                // "`r_refdef.vrect.x + r_refdef.vrect.width`" wide.
                Look::GlQuake | Look::Hexen2 => [x, 0, x.saturating_add(w), y],
                Look::QuakeSpasm => [x, 0, w, y],
            });
            let below = y.saturating_add(h);
            rects.push([x, below, w, foot.saturating_sub(below)]);
        }
        // QW-16.1: QuakeWorld's `Sbar_Draw` clears right of its bar itself, in its order.
        let quake_bar = match hud.bar_layout {
            BarLayout::Centred | BarLayout::Across => !hud.bar.is_empty(),
            BarLayout::QuakeWorld(_) | BarLayout::Hexen2 => false,
        };
        if sb_lines != 0 && quake_bar {
            match self.look {
                Look::GlQuake | Look::Hexen2 if width > BAR_WIDTH => {
                    rects.push([0, above_bar, width, sb_lines]);
                }
                Look::GlQuake | Look::Hexen2 => {}
                Look::QuakeSpasm => {
                    // REND-13.10: "`w = CLAMP (320.0f, scr_sbarscale.value * 320.0f,
                    // (float)glwidth); if (sb_lines && glwidth > w)`", beside the bar alone:
                    // its "`if (scr_sbaralpha.value < 1)`" row is never reached, `sb_lines`
                    // being 0 then.
                    let screen_width = f32_of_i32(width);
                    let w = self.canvases.bar_width(width);
                    if screen_width > w {
                        let side = (screen_width - w) / 2.0;
                        match hud.bar_layout {
                            BarLayout::Across => {
                                rects.push([
                                    truncate(w),
                                    above_bar,
                                    truncate(screen_width - w),
                                    sb_lines,
                                ]);
                            }
                            BarLayout::Centred | BarLayout::QuakeWorld(_) | BarLayout::Hexen2 => {
                                rects.push([0, above_bar, truncate(side), sb_lines]);
                                rects.push([
                                    truncate(side + w),
                                    above_bar,
                                    truncate(side),
                                    sb_lines,
                                ]);
                            }
                        }
                    }
                }
            }
        }
        let canvas = self.canvas(Anchor::Screen, BarWidth::Centred);
        let first = flat.vertices.len();
        for rect in rects {
            flat.tile(pic, rect, self.screen);
        }
        canvas.place(flat.vertices.get_mut(first..).unwrap_or_default());
    }

    /// The crosshair (VIEW-6.3) on the view rectangle (VIEW-6.4): GLQuake's look places it as
    /// the client's `view.c` says; QuakeSpasm's `SCR_DrawCrosshair` draws `'+'` at "`(-4, -4)`"
    /// of its canvas, "`0,0 is center of viewport`", at `scr_crosshairscale` "1".
    fn draw_crosshair(&self, hud: &Hud, flat: &mut FlatFrame) {
        let Some((settings, dialect)) = hud.crosshair else {
            return;
        };
        let vrect = self.view_rect(hud);
        let Some(crosshair) = settings.place(vrect, dialect) else {
            return;
        };
        let (crosshair, canvas) = match (self.look, crosshair) {
            (Look::QuakeSpasm, Crosshair::Char { .. } | Crosshair::Cross { .. }) => {
                // "`glOrtho (scr_vrect.width/-2/s, scr_vrect.width/2/s, scr_vrect.height/2/s,
                // scr_vrect.height/-2/s, ...); glViewport (scr_vrect.x, glheight - scr_vrect.y -
                // scr_vrect.height, scr_vrect.width & ~1, scr_vrect.height & ~1);`": 0,0 at the
                // view's centre, an odd height's spare row above the viewport.
                let [x, y, w, h] = vrect;
                let s = self.canvases.crosshair();
                let canvas = Canvas {
                    origin: [
                        x.saturating_add(w >> 1),
                        y.saturating_add(h & 1).saturating_add(h >> 1),
                    ]
                    .map(f32_of_i32),
                    scale: [s; 2],
                    width: w,
                    char_top: 0,
                };
                let ch = Crosshair::Char {
                    x: -CROSSHAIR_BACK,
                    y: -CROSSHAIR_BACK,
                    ch: CROSSHAIR_CHAR,
                };
                (ch, canvas)
            }
            // H2-28.4: uHexen2's `Draw_Crosshair` draws at the view's centre on its one layer.
            (Look::GlQuake | Look::Hexen2, crosshair) => {
                (crosshair, self.canvas(Anchor::Screen, BarWidth::Centred))
            }
        };
        let first = flat.vertices.len();
        match crosshair {
            Crosshair::Char { x, y, ch } => {
                self.draw_item(&HudItem::Char { x, y, ch }, canvas, flat);
            }
            Crosshair::Cross {
                pixmap,
                x,
                y,
                color,
            } => {
                // `glColor4ubv (d_8to24table[(byte) crosshaircolor.value])` over the texture,
                // `GL_MODULATE`.
                let texture = match pixmap {
                    CrossPixmap::QuakeWorld => CROSSHAIR,
                    CrossPixmap::Hexen2 => CROSSHAIR_HEXEN2,
                };
                if let Some((pic, _)) = self.pics.get(texture) {
                    let [r, g, b, _] = self.palette.rgba(color);
                    let channel = |c: u8| f32::from(c) / f32::from(CHANNEL_MAX);
                    let at = [x, y].map(|n| f32_of_i32(n.saturating_sub(CROSSHAIR_BACK)));
                    flat.quad(
                        Some(pic),
                        FlatBlend::AlphaTest,
                        at,
                        [CROSSHAIR_DRAWN; 2],
                        [[0.0, 0.0], [1.0, 1.0]],
                        [channel(r), channel(g), channel(b), 1.0],
                    );
                }
            }
        }
        canvas.place(flat.vertices.get_mut(first..).unwrap_or_default());
    }

    /// The canvas an item of `anchor` is drawn on (REND-13.7): GLQuake's one 640 wide layer,
    /// with the bar at its bottom, centred unless deathmatch (HUD-1), and the menus' 320 wide
    /// area centred across it; or QuakeSpasm's `GL_SetCanvas` on the window's own size
    /// (REND-13.10): the bar's 320 by 48 at the bottom centre, or across the screen in
    /// deathmatch, at its scale, and the menus' 320 by 200 centred both ways at theirs, each
    /// viewport's size truncated to whole pixels as `glViewport` takes it. `Draw_Character`
    /// tests its y in the coordinates of the layer it draws on (HUD-1.7): GLQuake's one layer,
    /// where the canvas's y 0 is at its origin, or QuakeSpasm's canvas, where it is 0, or 24 on
    /// the bar's, whose `Sbar_DrawCharacter` draws at `y + 24` on a canvas 48 high.
    fn canvas(&self, anchor: Anchor, bar: BarWidth) -> Canvas {
        let [width, height] = self.screen;
        let centring = width.saturating_sub(BAR_WIDTH) >> 1;
        let char_top = match (self.look, anchor) {
            (Look::GlQuake | Look::Hexen2, _) => 0,
            (Look::QuakeSpasm, Anchor::Bar) => HUD_SBAR_HEIGHT,
            (Look::QuakeSpasm, Anchor::Centered | Anchor::Top | Anchor::Screen) => 0,
        };
        let at = |x: i32, y: i32, w: i32| Canvas {
            origin: [f32_of_i32(x), f32_of_i32(y)],
            scale: [1.0; 2],
            width: w,
            char_top: match self.look {
                Look::GlQuake | Look::Hexen2 => y,
                Look::QuakeSpasm => char_top,
            },
        };
        let (w, h) = (f32_of_i32(width), f32_of_i32(height));
        match (anchor, self.look) {
            (Anchor::Bar, Look::GlQuake | Look::Hexen2) if bar == BarWidth::Screen => {
                at(0, height.saturating_sub(HUD_SBAR_HEIGHT), width)
            }
            (Anchor::Bar, Look::GlQuake | Look::Hexen2) => {
                at(centring, height.saturating_sub(HUD_SBAR_HEIGHT), BAR_WIDTH)
            }
            (Anchor::Centered | Anchor::Top, Look::GlQuake | Look::Hexen2) => {
                at(centring, 0, BAR_WIDTH)
            }
            (Anchor::Screen, _) => at(0, 0, width),
            (Anchor::Bar, Look::QuakeSpasm) => {
                // The canvas is 48 high; the client's bar items have their y 0 at its row 24,
                // where `Sbar_DrawPic` draws "`y + 24`".
                let s = self.canvases.bar(width);
                let canvas_height = HUD_SBAR_HEIGHT << 1;
                let bar_height = truncate(f32_of_i32(canvas_height) * s);
                let scale_y = f32_of_i32(bar_height) / f32_of_i32(canvas_height);
                let top = f32_of_i32(height.saturating_sub(bar_height))
                    + f32_of_i32(HUD_SBAR_HEIGHT) * scale_y;
                if bar == BarWidth::Screen {
                    // "`glOrtho (0, glwidth / s, 48, 0, ...); glViewport (glx, gly, glwidth,
                    // 48*s);`"
                    Canvas {
                        origin: [0.0, top],
                        scale: [s, scale_y],
                        width: truncate(w / s),
                        char_top,
                    }
                } else {
                    // "`glOrtho (0, 320, 48, 0, ...); glViewport (glx + (glwidth - 320*s) / 2,
                    // gly, 320*s, 48*s);`"
                    let across = truncate(f32_of_i32(BAR_WIDTH) * s);
                    Canvas {
                        origin: [
                            f32_of_i32(truncate((w - f32_of_i32(BAR_WIDTH) * s) / 2.0)),
                            top,
                        ],
                        scale: [f32_of_i32(across) / f32_of_i32(BAR_WIDTH), scale_y],
                        width: BAR_WIDTH,
                        char_top,
                    }
                }
            }
            (Anchor::Centered | Anchor::Top, Look::QuakeSpasm) => {
                // "`glOrtho (0, 640, 200, 0, ...); glViewport (glx + (glwidth - 320*s) / 2, gly +
                // (glheight - 200*s) / 2, 640*s, 200*s);`", y counted up from the bottom.
                let s = self.canvases.menu(self.screen);
                let menu = [BAR_WIDTH, MENU_HEIGHT].map(f32_of_i32);
                let left = truncate((w - menu[0] * s) / 2.0);
                let bottom = truncate((h - menu[1] * s) / 2.0);
                let [across, down] =
                    [MENU_CANVAS_WIDTH, MENU_HEIGHT].map(|n| truncate(f32_of_i32(n) * s));
                // H2-27.12: Hexen II's menu keeps its rows from the screen's top.
                let top = match anchor {
                    Anchor::Top => 0,
                    Anchor::Bar | Anchor::Screen | Anchor::Centered => {
                        height.saturating_sub(bottom).saturating_sub(down)
                    }
                };
                Canvas {
                    origin: [left, top].map(f32_of_i32),
                    scale: [
                        f32_of_i32(across) / f32_of_i32(MENU_CANVAS_WIDTH),
                        f32_of_i32(down) / f32_of_i32(MENU_HEIGHT),
                    ],
                    width: BAR_WIDTH,
                    char_top,
                }
            }
        }
    }

    /// QuakeSpasm's `CANVAS_CONSOLE` for the console and its notify lines (REND-13.10): the
    /// layer of `SCR_Conwidth_f`'s `vid.conwidth` by `vid.conheight` stretched over the screen,
    /// "`glOrtho (0, vid.conwidth, ...); glViewport (glx, gly, glwidth, glheight);`"; GLQuake's
    /// one layer.
    fn console_canvas(&self) -> Canvas {
        match self.look {
            Look::GlQuake | Look::Hexen2 => self.canvas(Anchor::Screen, BarWidth::Centred),
            Look::QuakeSpasm => {
                let [con_width, con_height] = self.canvases.console(self.screen);
                let [width, height] = self.screen;
                Canvas {
                    origin: [0.0; 2],
                    scale: [
                        f32_of_i32(width) / f32_of_i32(con_width.max(1)),
                        f32_of_i32(height) / f32_of_i32(con_height.max(1)),
                    ],
                    width: con_width,
                    char_top: 0,
                }
            }
        }
    }

    /// One item in its canvas's own coordinates, before [`Canvas::place`].
    #[expect(
        clippy::too_many_lines,
        reason = "one arm for each kind of item, each the `Draw_*` function it draws as"
    )]
    fn draw_item(&self, item: &HudItem, canvas: Canvas, flat: &mut FlatFrame) {
        let width = canvas.width;
        match item {
            HudItem::Pic { name, x, y } | HudItem::BarBack { name, x, y } => {
                // REND-13.10: QuakeSpasm draws the bar's backgrounds with `Sbar_DrawPicAlpha`,
                // "`glDisable (GL_ALPHA_TEST); glEnable (GL_BLEND); glColor4f(1,1,1,alpha);`".
                let (blend, alpha) = match self.look {
                    Look::QuakeSpasm if matches!(item, HudItem::BarBack { .. }) => {
                        (FlatBlend::Blended, self.canvases.bar_alpha)
                    }
                    Look::QuakeSpasm | Look::GlQuake | Look::Hexen2 => (FlatBlend::AlphaTest, 1.0),
                };
                if let Some((pic, image)) = self.pics.get(name) {
                    let at = [*x, *y].map(f32_of_i32);
                    let size = [f32_of_u32(image.width), f32_of_u32(image.height)];
                    flat.quad(
                        Some(pic),
                        blend,
                        at,
                        size,
                        [[0.0, 0.0], [1.0, 1.0]],
                        [1.0, 1.0, 1.0, alpha],
                    );
                }
            }
            HudItem::Lmp { path, x, y } => {
                if let Some((pic, image)) = self.pics.get(path) {
                    let x = lmp_left(*x, width, image.width);
                    let at = [x, *y].map(f32_of_i32);
                    let size = [f32_of_u32(image.width), f32_of_u32(image.height)];
                    flat.quad(
                        Some(pic),
                        FlatBlend::AlphaTest,
                        at,
                        size,
                        [[0.0, 0.0], [1.0, 1.0]],
                        WHITE,
                    );
                }
            }
            HudItem::Picture { path, x, y } => {
                if let Some((pic, image)) = self.pics.get(path) {
                    let size = [f32_of_u32(image.width), f32_of_u32(image.height)];
                    flat.quad(
                        Some(pic),
                        FlatBlend::Blended,
                        [*x, *y].map(f32_of_i32),
                        size,
                        [[0.0, 0.0], [1.0, 1.0]],
                        WHITE,
                    );
                }
            }
            HudItem::Char { x, y, ch }
            | HudItem::HighChar { x, y, ch }
            | HudItem::SmallChar { x, y, ch } => {
                // `Draw_Character`: the space is not drawn, nor a character above the screen
                // once its canvas places it (HUD-1.7); H2-23.1: Hexen II's fonts' cells.
                let y = *y;
                if canvas.above_screen(y) {
                    return;
                }
                let (font, texture) = match item {
                    HudItem::SmallChar { .. } => (SMALL_CHARS, Glyphs::small(*ch)),
                    HudItem::HighChar { .. } => {
                        (CONCHARS, self.pics.glyphs.cell(Glyphs::high(*ch)))
                    }
                    _ => (CONCHARS, self.pics.glyphs.cell(u16::from(*ch))),
                };
                let (Some(texture), Some((pic, _))) = (texture, self.pics.get(font)) else {
                    return;
                };
                let at = [f32_of_i32(*x), f32_of_i32(y)];
                flat.quad(
                    Some(pic),
                    FlatBlend::AlphaTest,
                    at,
                    [CHAR_SIDE; 2],
                    texture,
                    WHITE,
                );
            }
            HudItem::ConsoleBack {
                lines,
                height,
                forced,
            } => {
                // `Draw_ConsoleBackground`: opaque below three quarters, else `Draw_AlphaPic`
                // at `1.2 * lines / y` (CON-3.2).
                if let Some((pic, _)) = self.pics.get(CONBACK) {
                    let alpha = self
                        .look
                        .console_alpha(*lines, *height, *forced, &self.canvases);
                    let at = [0.0, f32_of_i32(lines.saturating_sub(*height))];
                    let size = [f32_of_i32(width), f32_of_i32(*height)];
                    // `Draw_AlphaPic` blends with the alpha test off; `Draw_Pic` tests it.
                    let translucent = if alpha < 1.0 {
                        FlatBlend::Blended
                    } else {
                        FlatBlend::AlphaTest
                    };
                    flat.quad(
                        Some(pic),
                        translucent,
                        at,
                        size,
                        [[0.0, 0.0], [1.0, 1.0]],
                        [1.0, 1.0, 1.0, alpha],
                    );
                }
            }
            HudItem::Backdrop { path } => {
                // H2-24.5: `Draw_IntermissionPic`, "`glVertex2f_fp(vid.width, vid.height)`".
                if let Some((pic, _)) = self.pics.get(path) {
                    let size = [self.screen[0], self.screen[1]].map(f32_of_i32);
                    flat.quad(
                        Some(pic),
                        FlatBlend::AlphaTest,
                        [0.0, 0.0],
                        size,
                        [[0.0, 0.0], [1.0, 1.0]],
                        WHITE,
                    );
                }
            }
            HudItem::Fade(Fade::Black) => {
                // `Draw_FadeScreen`: black over the whole screen, blended (REND-13.7).
                let size = [self.screen[0], self.screen[1]].map(f32_of_i32);
                flat.quad(
                    None,
                    FlatBlend::Blended,
                    [0.0, 0.0],
                    size,
                    [[0.0, 0.0], [1.0, 1.0]],
                    [0.0, 0.0, 0.0, self.look.fade_alpha()],
                );
            }
            HudItem::Fade(Fade::Gold(specks)) => {
                // H2-27.13: uHexen2's GL `Draw_FadeScreen`, "`glColor4f_fp (248.0/255.0,
                // 220.0/255.0, 120.0/255.0, 0.1);`" over the screen, then each speck at 0.018.
                let gold = HEXEN2_FADE_GOLD.map(|c| f32::from(c) / f32::from(CHANNEL_MAX));
                let [r, g, b] = gold;
                let size = [self.screen[0], self.screen[1]].map(f32_of_i32);
                flat.quad(
                    None,
                    FlatBlend::Blended,
                    [0.0, 0.0],
                    size,
                    [[0.0, 0.0], [1.0, 1.0]],
                    [r, g, b, HEXEN2_FADE_ALPHA],
                );
                for speck in specks {
                    let [from, to] = speck.corners(self.screen);
                    let [x, y] = from.map(f32_of_i32);
                    let [w, h] = [to[0].saturating_sub(from[0]), to[1].saturating_sub(from[1])]
                        .map(f32_of_i32);
                    flat.quad(
                        None,
                        FlatBlend::Blended,
                        [x, y],
                        [w, h],
                        [[0.0, 0.0], [1.0, 1.0]],
                        [r, g, b, HEXEN2_SPECK_ALPHA],
                    );
                }
            }
            HudItem::SubPic { name, x, y, src } => {
                // QW-16.3: `Draw_SubPic`, the part's texture coordinates "`gl->sl +
                // (srcx*oldglwidth)/pic->width`" and on, drawn `width` by `height`.
                if let Some((pic, image)) = self.pics.get(name) {
                    let [sx, sy, sw, sh] = src.map(f32_of_i32);
                    let [iw, ih] = [image.width, image.height].map(f32_of_u32);
                    flat.quad(
                        Some(pic),
                        FlatBlend::AlphaTest,
                        [*x, *y].map(f32_of_i32),
                        [sw, sh],
                        [[sx / iw, sy / ih], [(sx + sw) / iw, (sy + sh) / ih]],
                        WHITE,
                    );
                }
            }
            HudItem::NetGraph { x, y, texels } => {
                // QW-17.2: "`glTexImage2D (GL_TEXTURE_2D, 0, gl_alpha_format, NET_TIMINGS,
                // NET_GRAPHHEIGHT, ...)`", then the quad at its size.
                if let Some((pic, image)) = self.pics.get(NET_GRAPH) {
                    flat.net_graph = Some(self.palette.net_graph_image(texels));
                    flat.quad(
                        Some(pic),
                        FlatBlend::AlphaTest,
                        [*x, *y].map(f32_of_i32),
                        [image.width, image.height].map(f32_of_u32),
                        [[0.0, 0.0], [1.0, 1.0]],
                        WHITE,
                    );
                }
            }
            HudItem::TileClear { x, y, w, h } => {
                // QW-16.1: `Draw_TileClear`, the backtile from the layer's origin.
                if let Some((pic, _)) = self.pics.get(BACKTILE) {
                    flat.tile(pic, [*x, *y, *w, *h], self.screen);
                }
            }
            HudItem::BigChar { x, y, cell } => {
                // H2-27.1: `Draw_BigCharacter`, "`fcol = col*xsize; frow = row*ysize;`".
                if let Some((pic, _)) = self.pics.get(BIGFONT) {
                    let column = f32::from(cell.checked_rem(BIG_COLUMNS).unwrap_or(0));
                    let row = f32::from(cell.checked_div(BIG_COLUMNS).unwrap_or(0));
                    let s = column * BIG_CELL_WIDTH;
                    let t = row * BIG_CELL_HEIGHT;
                    flat.quad(
                        Some(pic),
                        FlatBlend::AlphaTest,
                        [*x, *y].map(f32_of_i32),
                        [BIG_CELL_SIDE; 2],
                        [[s, t], [s + BIG_CELL_WIDTH, t + BIG_CELL_HEIGHT]],
                        WHITE,
                    );
                }
            }
            HudItem::Lowered { path, x, down } => {
                // H2-27.2: `ScrollTitle`'s "`finaly = ((float)p->height * TitlePercent) -
                // p->height;`", and `Draw_PicCropped`'s rows above the top left out.
                if let Some((pic, image)) = self.pics.get(path) {
                    let x = lmp_left(*x, width, image.width);
                    let height = f32_of_u32(image.height);
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "spec H2-27.2: the float product stored in the int `finaly`"
                    )]
                    let top = f32_of_i32((height * down.get() - height) as i32);
                    let shown = height + top.min(0.0);
                    if shown > 0.0 {
                        let cut = (height - shown) / height;
                        flat.quad(
                            Some(pic),
                            FlatBlend::AlphaTest,
                            [f32_of_i32(x), top.max(0.0)],
                            [f32_of_u32(image.width), shown],
                            [[0.0, cut], [1.0, 1.0]],
                            WHITE,
                        );
                    }
                }
            }
            HudItem::Fill { x, y, w, h, color } => {
                // `Draw_Fill`: `host_basepal[c*3]/255.0`, the colour before the gamma.
                let [r, g, b, _] = self.palette.rgba(u8::try_from(*color).unwrap_or(0));
                let color = [
                    f32::from(r) / f32::from(CHANNEL_MAX),
                    f32::from(g) / f32::from(CHANNEL_MAX),
                    f32::from(b) / f32::from(CHANNEL_MAX),
                    1.0,
                ];
                let at = [*x, *y].map(f32_of_i32);
                flat.quad(
                    None,
                    FlatBlend::AlphaTest,
                    at,
                    [*w, *h].map(f32_of_i32),
                    [[0.0, 0.0], [1.0, 1.0]],
                    color,
                );
            }
        }
    }
}

impl Model {
    /// Whether an alias model faces the eye, `EF_FACE_VIEW` (H2-22.8); no other model does.
    fn facing(&self) -> Facing {
        match self {
            Self::Alias(model, _) => model.facing(),
            Self::Md5(..)
            | Self::Animated(..)
            | Self::Sprite(..)
            | Self::Submodel(_)
            | Self::External
            | Self::None => Facing::Entity,
        }
    }

    /// Whether an alias model has `EF_ROTATE` (H2-22.1); no other model does.
    fn rotation(&self) -> Rotates {
        match self {
            Self::Alias(model, _) => model.rotation(),
            Self::Md5(..)
            | Self::Animated(..)
            | Self::Sprite(..)
            | Self::Submodel(_)
            | Self::External
            | Self::None => Rotates::No,
        }
    }

    /// An alias or an MD5 model's bounds' middle, where uHexen2 finds its light (H2-28.6);
    /// 0 for another, which is never lit.
    fn middle(&self) -> f32 {
        match self {
            Self::Alias(model, _) => model.middle(),
            Self::Md5(model, _) => model.middle(),
            Self::Animated(mesh, _) => mesh.middle(),
            Self::Sprite(..) | Self::Submodel(_) | Self::External | Self::None => 0.0,
        }
    }

    /// An alias or an MD5 model's `maxs[2]` and shading, which QuakeSpasm lights it by
    /// (REND-13.21); another is never lit.
    fn lit_as(&self) -> (f32, Shading) {
        match self {
            Self::Alias(model, _) => (model.top(), model.shading()),
            Self::Md5(model, _) => (model.top(), model.shading()),
            Self::Animated(mesh, _) => (mesh.top(), Shading::Lit),
            Self::Sprite(..) | Self::Submodel(_) | Self::External | Self::None => {
                (0.0, Shading::Lit)
            }
        }
    }

    /// An alias or an MD5 model's triangles for `entity` into `out`, a run for each skin
    /// (REND-4, REND-13); nothing for another model.
    fn draw_alias(
        &self,
        entity: &AliasEntity,
        shown: Option<&Animation>,
        (time, eye, palette): (f32, &Eye, &Palette),
        out: &mut ModelFrame,
    ) {
        match self {
            Self::Alias(model, first) => model.draw_skinned(*first, entity, time, out),
            Self::Md5(model, first) => {
                let (blend, pass) = entity.blending();
                let mut start = out.vertices.len();
                for (count, image) in model.draw(entity, f64::from(time), &mut out.vertices) {
                    out.draws.push(AliasDraw {
                        skin: first.saturating_add(image),
                        first: u32_of(start),
                        count: u32_of(count),
                        pass,
                        blend,
                        sort: Sort::of(pass),
                    });
                    start = start.saturating_add(count);
                }
            }
            Self::Animated(mesh, first) => {
                let mut start = out.vertices.len();
                for run in mesh.draw(entity, shown, (time, eye), palette, &mut out.vertices) {
                    out.draws.push(AliasDraw {
                        skin: first.saturating_add(run.image),
                        first: u32_of(start),
                        count: u32_of(run.vertices),
                        pass: run.sort.pass(),
                        blend: SkinBlend::Pass(run.state),
                        sort: run.sort,
                    });
                    start = start.saturating_add(run.vertices);
                }
            }
            Self::Sprite(..) | Self::Submodel(_) | Self::External | Self::None => {}
        }
    }
}

impl AliasModel {
    /// An entity's alias triangles into `out`, drawn with its skin (REND-4).
    fn draw_skinned(
        &self,
        first_skin: usize,
        entity: &AliasEntity,
        time: f32,
        out: &mut ModelFrame,
    ) {
        let start = out.vertices.len();
        let image = self.draw(entity, f64::from(time), &mut out.vertices);
        let (blend, pass) = self.blending(entity);
        out.draws.push(AliasDraw {
            skin: first_skin.saturating_add(image),
            first: u32_of(start),
            count: u32_of(out.vertices.len().saturating_sub(start)),
            pass,
            blend,
            sort: Sort::of(pass),
        });
    }
}

/// Where a 2D item's canvas sits on the screen: its top left and its scale, and how wide it is
/// in its own units (REND-13.7).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Canvas {
    origin: [f32; 2],
    /// Its units' size on the screen, across and down.
    scale: [f32; 2],
    width: i32,
    /// Where the canvas's y 0 is in the coordinates `Draw_Character` tests (HUD-1.7).
    char_top: i32,
}

impl Canvas {
    /// The vertices drawn in the canvas's units moved onto the screen.
    fn place(self, vertices: &mut [FlatVertex]) {
        for vertex in vertices {
            let [x, y] = vertex.position;
            vertex.position = [
                self.origin[0] + x * self.scale[0],
                self.origin[1] + y * self.scale[1],
            ];
        }
    }

    /// Whether a character at the canvas's `y` is wholly above the screen: `Draw_Character`'s
    /// "`if (y <= -8)`", on the y of the layer it draws on (HUD-1.7).
    const fn above_screen(self, y: i32) -> bool {
        self.char_top.saturating_add(y) <= CHAR_OFF_TOP
    }
}

/// Where an `lmp` picture `image_width` wide starts on a canvas `width` wide:
/// `Draw_Pic ((vid.width - pic->width)/2, ...)` when centred.
fn lmp_left(x: LmpX, width: i32, image_width: u32) -> i32 {
    match x {
        LmpX::At(x) => x,
        LmpX::Centred => centred(width, image_width),
        // QW-16.6: "`160-pic->width/2`".
        LmpX::Around(centre) => centre.saturating_sub(i32::try_from(image_width >> 1).unwrap_or(0)),
    }
}

/// `(vid.width - pic->width)/2`: the left edge that centres a picture `image_width` wide in a
/// canvas `width` wide.
fn centred(width: i32, image_width: u32) -> i32 {
    width
        .saturating_sub(i32::try_from(image_width).unwrap_or(0))
        .wrapping_div(2)
}

/// How wide the status bar's canvas is: centred at the bar's own width, or the screen's
/// (HUD-1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BarWidth {
    /// Centred, 320 wide.
    Centred,
    /// Across the screen, as in deathmatch.
    Screen,
}

impl FlatFrame {
    /// `Draw_TileClear (x, y, w, h)` (VIEW-6.7): the picture `pic` repeated every [`TILE_SIDE`]
    /// units from the layer's origin, "`glTexCoord2f (x/64.0, y/64.0)`", over `rect` clipped to
    /// `screen`, one quad a tile.
    fn tile(&mut self, pic: usize, [x, y, w, h]: [i32; 4], [width, height]: [i32; 2]) {
        let (left, top) = (x.max(0), y.max(0));
        let right = x.saturating_add(w).min(width);
        let bottom = y.saturating_add(h).min(height);
        let start = |n: i32| n.saturating_sub(n.rem_euclid(TILE_SIDE));
        let side = f32_of_i32(TILE_SIDE);
        let mut row = start(top);
        while row < bottom {
            let (y0, y1) = (row.max(top), row.saturating_add(TILE_SIDE).min(bottom));
            let mut column = start(left);
            while column < right {
                let (x0, x1) = (
                    column.max(left),
                    column.saturating_add(TILE_SIDE).min(right),
                );
                let uv = |n: i32, cell: i32| f32_of_i32(n.saturating_sub(cell)) / side;
                self.quad(
                    Some(pic),
                    FlatBlend::AlphaTest,
                    [x0, y0].map(f32_of_i32),
                    [x1.saturating_sub(x0), y1.saturating_sub(y0)].map(f32_of_i32),
                    [[uv(x0, column), uv(y0, row)], [uv(x1, column), uv(y1, row)]],
                    WHITE,
                );
                column = column.saturating_add(TILE_SIDE);
            }
            row = row.saturating_add(TILE_SIDE);
        }
    }

    /// A quad of the 2D layer at `at` of `size`, its texture from `texture[0]` to `texture[1]`,
    /// joined to the last draw when it uses the same picture and blending.
    fn quad(
        &mut self,
        pic: Option<usize>,
        blend: FlatBlend,
        at: [f32; 2],
        size: [f32; 2],
        texture: [[f32; 2]; 2],
        color: [f32; 4],
    ) {
        let [x, y] = at;
        let [w, h] = size;
        let [[s0, t0], [s1, t1]] = texture;
        let corner = |position, texture| FlatVertex {
            position,
            texture,
            color,
        };
        let [a, b, c, d] = [
            corner([x, y], [s0, t0]),
            corner([x + w, y], [s1, t0]),
            corner([x + w, y + h], [s1, t1]),
            corner([x, y + h], [s0, t1]),
        ];
        let first = u32_of(self.vertices.len());
        self.vertices.extend([a, b, c, a, c, d]);
        match self.draws.last_mut() {
            Some(last) if last.pic == pic && last.blend == blend => {
                last.count = last.count.saturating_add(QUAD_VERTICES);
            }
            _ => self.draws.push(FlatDraw {
                pic,
                blend,
                first,
                count: QUAD_VERTICES,
            }),
        }
    }
}

/// The fog and its fade, `Fog_Update`, `Fog_GetColor` and `Fog_GetDensity` (REND-10.2,
/// REND-10.3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogState {
    /// The values faded to.
    fog: Fog,
    /// The values faded from.
    old: Fog,
    /// `fade_time`: how long the fade takes.
    fade_time: f32,
    /// `fade_done`: when it ends.
    fade_done: f32,
}

impl FogState {
    /// `fog` with no fade.
    #[must_use]
    pub const fn new(fog: Fog) -> Self {
        Self {
            fog,
            old: fog,
            fade_time: 0.0,
            fade_done: 0.0,
        }
    }

    /// `Fog_Update (density, red, green, blue, time)` at `now` (`cl.time`): with `time`
    /// above 0 a fade from the values now in force (a fade in progress from where it has
    /// got to) to `fog` over `time` seconds; with `time` 0, `fog` at once (REND-10.2).
    pub fn update(&mut self, fog: Fog, time: f32, now: f32) {
        if time > 0.0 {
            // "save previous settings for fade": from where a fade in progress is now.
            if self.fade_done > now {
                let reached = self.at_raw(now);
                self.old = reached;
            } else {
                self.old = self.fog;
            }
        }
        self.fog = fog;
        self.fade_time = time;
        self.fade_done = now + time;
    }

    /// `Fog_FogCommand_f` at `now` with `args`, its words after `fog` read with `Q_atof`
    /// (REND-10.6): by their count, the density; the density and a fade's time; the colour;
    /// the density and the colour; or all four and the time, the fields not given those last
    /// set. The density is raised to 0 when below it and each channel kept within 0 to 1
    /// before `Fog_Update`. With no words, or more than five, nothing changes and the usage and
    /// the values last set are returned for the console.
    pub fn command(&mut self, args: &[f32], now: f32) -> Option<String> {
        let (density, color, time) = match *args {
            [density] => (density, self.fog.color, 0.0),
            [density, time] => (density, self.fog.color, time),
            [red, green, blue] => (self.fog.density, [red, green, blue], 0.0),
            [density, red, green, blue] => (density, [red, green, blue], 0.0),
            [density, red, green, blue, time] => (density, [red, green, blue], time),
            _ => return Some(self.usage()),
        };
        // "`if      (d < 0.0f) d = 0.0f;`": a NaN is kept, as C's comparison is false.
        let density = if density < 0.0 { 0.0 } else { density };
        // `clamp` keeps a NaN as C's two comparisons do.
        let color = color.map(|channel| channel.clamp(0.0, 1.0));
        self.update(Fog { color, density }, time, now);
        None
    }

    /// [`FogState::command`] of the console's `fog` with its words, `argv`, the name first, each
    /// after it read with `Q_atof` (REND-10.6).
    pub fn command_words(&mut self, argv: &[Vec<u8>], now: f32) -> Option<String> {
        let args: Vec<f32> = argv
            .iter()
            .skip(1)
            .map(|word| q_atof(&String::from_utf8_lossy(word)))
            .collect();
        self.command(&args, now)
    }

    /// `Fog_FogCommand_f`'s usage and "`current values:`", each with `%f` (REND-10.6).
    fn usage(&self) -> String {
        let [red, green, blue] = self.fog.color;
        format!(
            "usage:\n   fog <density>\n   fog <red> <green> <blue>\n   \
             fog <density> <red> <green> <blue>\ncurrent values:\n   \"density\" is \"{:.6}\"\n   \
             \"red\" is \"{red:.6}\"\n   \"green\" is \"{green:.6}\"\n   \"blue\" is \"{blue:.6}\"\n",
            self.fog.density
        )
    }

    /// The colour and density at `now`: while a fade is in progress, `f * old + (1 - f) *
    /// new` with `f = (fade_done - cl.time) / fade_time`; the colour's channels clamped to 0
    /// to 1 and rounded to the nearest 1/255 (REND-10.3).
    #[must_use]
    pub fn at(&self, now: f32) -> Fog {
        let mut fog = self.at_raw(now);
        for channel in &mut fog.color {
            // "find closest 24-bit RGB value, so solid-colored sky can match the fog perfectly"
            let most = f32::from(CHANNEL_MAX);
            *channel = (channel.clamp(0.0, 1.0) * most).round() / most;
        }
        fog
    }

    /// The mix before the clamp and the rounding.
    fn at_raw(&self, now: f32) -> Fog {
        if self.fade_done > now {
            let f = (self.fade_done - now) / self.fade_time;
            let mut color = self.fog.color;
            for (channel, (old, new)) in color
                .iter_mut()
                .zip(self.old.color.into_iter().zip(self.fog.color))
            {
                *channel = f * old + (1.0 - f) * new;
            }
            Fog {
                color,
                density: f * self.old.density + (1.0 - f) * self.fog.density,
            }
        } else {
            self.fog
        }
    }
}

/// `Fog_ParseWorldspawn`: the worldspawn's `fog` key read with `sscanf ("%f %f %f %f")`
/// as density, red, green and blue, a shorter value setting only the leading fields; no
/// fog and grey without it (REND-10.1).
#[must_use]
pub(crate) fn fog_parse_worldspawn(entities: &[u8]) -> Fog {
    let mut fog = Fog::default();
    let text = String::from_utf8_lossy(entities);
    // The worldspawn is the first entity.
    let Some(block) = text.split('}').next() else {
        return fog;
    };
    let mut fields = block.split('"').skip(1).step_by(2);
    while let (Some(key), Some(value)) = (fields.next(), fields.next()) {
        if key != "fog" {
            continue;
        }
        let mut numbers = value
            .split_whitespace()
            .map_while(|n| n.parse::<f32>().ok());
        if let Some(density) = numbers.next() {
            fog.density = density;
        }
        for channel in &mut fog.color {
            match numbers.next() {
                Some(value) => *channel = value,
                None => break,
            }
        }
    }
    fog
}

/// A client's frame or skin as the index the renderer draws, toward zero; a negative one is
/// out of every model's range, which draws 0 (REND-4.2, REND-4.4).
fn index_of(value: i32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

fn u32_of(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// C's float to `GLint` conversion, toward zero, of a canvas's viewport (REND-13.10).
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec REND-13.10: glViewport takes the float sizes as GLint, toward zero"
)]
fn truncate(value: f32) -> i32 {
    value as i32
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a screen position in pixels, exact in f32"
)]
const fn f32_of_i32(value: i32) -> f32 {
    value as f32
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a picture's size in pixels, exact in f32"
)]
const fn f32_of_u32(value: u32) -> f32 {
    value as f32
}

mod rsshot;

pub use self::rsshot::{ReadPixels, Stamps};

#[cfg(test)]
mod tests;
