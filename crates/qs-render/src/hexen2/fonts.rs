// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2005-2012 O.Sezer <sezero@users.sourceforge.net>
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/gl_draw.c, Draw_Init, Draw_Character, Draw_SmallCharacter

//! Hexen II's two fonts (H2-23.1): the console's `gfx/menu/conchars.lmp`, 512 characters of 8
//! by 8 pixels in rows of 32, and the status bar's `tinyfont` lump, 64 of them in rows of 16.

use qs_wad::QPic;

use crate::mesh::{Image, Palette};

/// `Draw_Init`'s "`if (fs_filesize != 256*128)`": the console font's width and height.
pub(crate) const CONCHARS_SIZE: [usize; 2] = [256, 128];
/// "`char_smalltexture = GL_LoadTexture ("smallcharset", chars, 128, 32, ...)`".
pub(crate) const SMALL_SIZE: [usize; 2] = [128, 32];
/// "`if (chars[i] == 0) chars[i] = 255; // proper transparent color`".
const HOLE: u8 = 0;
const TRANSPARENT: u8 = 255;

/// Which grid the console font's characters are cut from (H2-23.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Glyphs {
    /// Quake's `conchars` lump: "`num &= 255`", 16 a row, "`frow = row*0.0625`".
    #[default]
    Quake,
    /// Hexen II's `gfx/menu/conchars.lmp`: "`num &= 511`", "`row = num >> 5; col = num &
    /// 31;`", "`xsize = 0.03125; ysize = 0.0625;`".
    Hexen2,
}

/// The space, which `Draw_Character` does not draw: "`if (num == 32) return;`".
const SPACE: u16 = 32;
/// Quake's "`num &= 255`" and Hexen II's "`num &= 511`".
const QUAKE_MASK: u16 = 0xff;
const HEXEN2_MASK: u16 = 0x1ff;
/// The characters across each grid's row and down its columns.
const QUAKE_GRID: [u16; 2] = [16, 16];
const HEXEN2_GRID: [u16; 2] = [32, 16];
/// The status bar font's grid: "`row = num >> 4; col = num & 15;`", "`xsize = 0.0625; ysize =
/// 0.25;`".
const SMALL_GRID: [u16; 2] = [16, 4];
/// `Draw_SmallCharacter`'s mapping: "`num -= 64`" for a small letter, "`num -= 32`" for the
/// rest from the space to `_`.
const SMALL_LOWER_SHIFT: u8 = 64;
const SMALL_SHIFT: u8 = 32;
/// The last character the status bar's font has, `'_'`.
const SMALL_LAST: u8 = b'_';

impl Glyphs {
    /// The texture's corners of character `num` of the console font, `None` for the space
    /// once masked.
    pub(crate) fn cell(self, num: u16) -> Option<[[f32; 2]; 2]> {
        let (mask, grid) = match self {
            Self::Quake => (QUAKE_MASK, QUAKE_GRID),
            Self::Hexen2 => (HEXEN2_MASK, HEXEN2_GRID),
        };
        let num = num & mask;
        (num != SPACE).then(|| cell_of(num, grid))
    }

    /// The character Hexen II's `Draw_Character (x, y, ch + 256)` draws.
    pub(crate) fn high(ch: u8) -> u16 {
        u16::from(ch).saturating_add(QUAKE_MASK).saturating_add(1)
    }

    /// `Draw_SmallCharacter`'s cell of the status bar font for `ch`: below the space nothing,
    /// a small letter its capital's, past `_` nothing, else less 32; 0 is not drawn.
    pub(crate) fn small(ch: u8) -> Option<[[f32; 2]; 2]> {
        let num = match ch {
            b'a'..=b'z' => ch.wrapping_sub(SMALL_LOWER_SHIFT),
            ..SMALL_SHIFT => 0,
            SMALL_SHIFT..=SMALL_LAST => ch.wrapping_sub(SMALL_SHIFT),
            _ => 0,
        };
        (num != 0).then(|| cell_of(u16::from(num), SMALL_GRID))
    }
}

/// The corners of cell `num` of a grid `[across, down]`, as fractions of the texture.
fn cell_of(num: u16, [across, down]: [u16; 2]) -> [[f32; 2]; 2] {
    let (row, column) = (
        num.checked_div(across).unwrap_or(0),
        num.checked_rem(across).unwrap_or(0),
    );
    let size = [1.0 / f32::from(across), 1.0 / f32::from(down)];
    let at = [f32::from(column) * size[0], f32::from(row) * size[1]];
    [at, [at[0] + size[0], at[1] + size[1]]]
}

impl Palette {
    /// A raw font of `[width, height]` through this palette, `Draw_Init`'s 0 made 255, "proper
    /// transparent color"; `None` for bytes too few.
    pub(crate) fn font_image(&self, bytes: &[u8], [width, height]: [usize; 2]) -> Option<Image> {
        let pixels: Vec<u8> = bytes
            .get(..width.checked_mul(height)?)?
            .iter()
            .map(|&p| if p == HOLE { TRANSPARENT } else { p })
            .collect();
        Some(self.pic_image(&QPic {
            width,
            height,
            pixels: &pixels,
        }))
    }
}

#[cfg(test)]
mod tests;
