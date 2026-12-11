// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2005-2012 O.Sezer <sezero@users.sourceforge.net>
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/gl_draw.c, GL_LoadPixmap, Draw_Init

//! Hexen II's crosshair texture (H2-25.14): uHexen2's `cs_data` pixmap, "`This is actually the
//! QuakeWorld crosshair which Raven didn't bother changing`", loaded by `GL_LoadPixmap` as a
//! 32 by 32 white texture with `TEX_LINEAR` and drawn 16 by 16.

use crate::mesh::Image;

/// The pixmap's side, "`unsigned char pixels[32*32][4];`".
const PIXMAP_SIDE: usize = 32;
/// The side it is drawn at, "`Our crosshair is now 32x32, but we're drawing 16x16 here`".
const DRAWN_SIDE: usize = 16;
/// How many pixmap texels a drawn texel covers along each axis, 32 over 16.
const SHRINK: usize = 2;
/// The texels a drawn texel averages, and the bytes of the drawn image.
const BLOCK: u32 = 4;
const RGBA_BYTES: usize = DRAWN_SIDE * DRAWN_SIDE * 4;
/// `GL_LoadPixmap`: "`'0'-'7' are brightness levels`", each "`(data[i] - '0') * 32`" of alpha,
/// any other character transparent.
const LEVEL_ALPHA: u8 = 32;
/// White, the pixmap's colour.
const WHITE: u8 = u8::MAX;

/// `cs_data`, a row of 32 characters each.
const CS_DATA: [&str; PIXMAP_SIDE] = [
    "................................",
    "................................",
    "..............7777..............",
    "..............7777..............",
    "..............7777..............",
    "..............7777..............",
    "................................",
    "................................",
    "................................",
    "................................",
    "..............7777..............",
    "..............7777..............",
    "..............7777..............",
    "..............7777..............",
    "..7777....7777....7777....7777..",
    "..7777....7777....7777....7777..",
    "..7777....7777....7777....7777..",
    "..7777....7777....7777....7777..",
    "..............7777..............",
    "..............7777..............",
    "..............7777..............",
    "..............7777..............",
    "................................",
    "................................",
    "................................",
    "................................",
    "..............7777..............",
    "..............7777..............",
    "..............7777..............",
    "..............7777..............",
    "................................",
    "................................",
];

/// A pixmap character's alpha, `GL_LoadPixmap`'s.
fn alpha(texel: u8) -> u8 {
    if (b'0'..b'8').contains(&texel) {
        texel.saturating_sub(b'0').saturating_mul(LEVEL_ALPHA)
    } else {
        0
    }
}

/// The cross as it is drawn: the pixmap's alpha averaged over each 2 by 2 block, which is what
/// `TEX_LINEAR` samples at each pixel's centre when 32 texels are drawn across 16 pixels, every
/// texel white. The 2D layer samples its pictures by the nearest texel, so the average is taken
/// here.
#[must_use]
pub(crate) fn image() -> Image {
    let at = |x: usize, y: usize| {
        CS_DATA
            .get(y)
            .and_then(|row| row.as_bytes().get(x))
            .map_or(0, |&texel| u32::from(alpha(texel)))
    };
    let mut rgba = Vec::with_capacity(RGBA_BYTES);
    for y in 0..DRAWN_SIDE {
        for x in 0..DRAWN_SIDE {
            let (left, top) = (x.saturating_mul(SHRINK), y.saturating_mul(SHRINK));
            let sum: u32 = (0..SHRINK)
                .flat_map(|dy| (0..SHRINK).map(move |dx| (dx, dy)))
                .map(|(dx, dy)| at(left.saturating_add(dx), top.saturating_add(dy)))
                .sum();
            let average = sum.checked_div(BLOCK).unwrap_or(0);
            rgba.extend([
                WHITE,
                WHITE,
                WHITE,
                u8::try_from(average).unwrap_or(u8::MAX),
            ]);
        }
    }
    let side = u32::try_from(DRAWN_SIDE).unwrap_or(0);
    Image {
        width: side,
        height: side,
        rgba,
    }
}

#[cfg(test)]
mod tests;
