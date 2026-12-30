// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_font.c, Font_LoadPlaceholderGlyph

//! What is drawn for a character that a font does not have (FTEMAT-8).

use super::{GlyphColors, Shape};
use crate::mesh::Image;
use crate::{CHANNEL_MAX, RGBA_BYTES};

const WHITE: [u8; RGBA_BYTES] = [CHANNEL_MAX; RGBA_BYTES];
const CLEAR: [u8; RGBA_BYTES] = [0; RGBA_BYTES];
const RED: [u8; RGBA_BYTES] = [CHANNEL_MAX, 0, 0, CHANNEL_MAX];

/// The ends and the middle of a bar, and the mark on it.
const BAR_LEFT: u32 = 0xe080;
const BAR_MIDDLE: u32 = 0xe081;
const BAR_RIGHT: u32 = 0xe082;
const BAR_MARK: u32 = 0xe083;
/// The parts of a line across.
const LINE: core::ops::RangeInclusive<u32> = 0xe01d..=0xe01f;
const CURSOR: u32 = 0xe00b;
const ARROW: u32 = 0xe00d;
/// These are not drawn larger than so many pixels, and have lines of an eighth of that.
const LARGEST: u32 = 16;
const LINES: u32 = 8;

/// The digits, three pixels wide and five high, each row in three bits, the topmost row the lowest.
#[rustfmt::skip]
const DIGITS: [[u8; 5]; 16] = [
    [7, 5, 5, 5, 7], [2, 2, 2, 2, 2], [7, 1, 7, 4, 7], [7, 1, 3, 1, 7],
    [5, 5, 7, 1, 1], [7, 4, 7, 1, 7], [4, 4, 7, 5, 7], [7, 1, 1, 1, 1],
    [7, 5, 7, 5, 7], [7, 5, 7, 1, 1], [7, 5, 7, 5, 5], [6, 5, 7, 5, 6],
    [7, 5, 4, 5, 7], [6, 5, 5, 5, 6], [7, 4, 6, 4, 7], [7, 4, 6, 4, 4],
];
const DIGIT_HEIGHT: u32 = 5;
/// A digit and the space after it.
const DIGIT_STEP: u32 = 4;
/// Two rows of digits with a space between them.
const TWO_ROWS: u32 = 11;
/// The bits of a digit's row, from its left.
const DIGIT_BITS: [u8; 3] = [4, 2, 1];

/// The placeholder of `code` in a font of `height` pixels.
pub(super) fn shape(code: u32, height: i32) -> Shape {
    let high = u32::try_from(height).unwrap_or(1).max(1);
    let small = high.min(LARGEST);
    let thick = small.checked_div(LINES).unwrap_or(0).max(1);
    let (image, gap) = match code {
        BAR_LEFT | BAR_MIDDLE | BAR_RIGHT | BAR_MARK => (bar(code, small, thick), 0),
        _ if LINE.contains(&code) => (Image::filled(small, thick, WHITE), 0),
        CURSOR => (Image::filled(thick, small, WHITE), 1),
        ARROW => (arrow(small), 1),
        _ => (number(code, high), 1),
    };
    let [width, tall] = [image.width, image.height].map(|side| i32::try_from(side).unwrap_or(0));
    let space = height.saturating_sub(tall).saturating_sub(1);
    Shape {
        image,
        left: 0,
        top: space.checked_div(2).unwrap_or(0),
        advance: width.saturating_add(gap),
        colors: GlyphColors::Own,
    }
}

fn bar(code: u32, width: u32, thick: u32) -> Image {
    let mut image = Image::filled(width, thick.saturating_mul(3), WHITE);
    let left_end = if code == BAR_LEFT { thick } else { 0 };
    let right_end = if code == BAR_RIGHT { thick } else { 0 };
    if code != BAR_MARK {
        for y in thick..thick.saturating_mul(2) {
            for x in left_end..width.saturating_sub(right_end) {
                image.set_texel(x, y, CLEAR);
            }
        }
    }
    image
}

fn arrow(height: u32) -> Image {
    let width = height.saturating_add(1).checked_div(2).unwrap_or(0);
    let mut image = Image::filled(width, height, WHITE);
    for row in 0..width {
        let other = height.saturating_sub(row).saturating_sub(1);
        for x in row.saturating_add(1)..width {
            image.set_texel(x, row, CLEAR);
            image.set_texel(x, other, CLEAR);
        }
    }
    image
}

/// The number of a character in red on white: in two rows where there is room.
fn number(code: u32, height: u32) -> Image {
    /// The bits of a digit.
    const BITS: u32 = 4;
    let digits = code
        .checked_ilog2()
        .unwrap_or(0)
        .wrapping_shr(2)
        .saturating_add(1);
    let is_double = height >= TWO_ROWS;
    let (across, high) = if is_double {
        (digits.div_ceil(2), TWO_ROWS)
    } else {
        (digits.max(2), DIGIT_HEIGHT)
    };
    let width = across.saturating_mul(DIGIT_STEP).saturating_sub(1);
    let border = u32::from(high.saturating_add(2) < height);
    let with_border = |side: u32| side.saturating_add(border.saturating_mul(2));
    let mut image = Image::filled(with_border(width), with_border(high), WHITE);
    let count = if is_double {
        across.saturating_mul(2)
    } else {
        across
    };
    // The first is the lowest digit, which is the last of the last row.
    for place in 0..count {
        let digit = code.checked_shr(place.saturating_mul(BITS)).unwrap_or(0);
        let [digit, ..] = (digit & 0xf).to_le_bytes();
        let Some(rows) = DIGITS.get(usize::from(digit)) else {
            continue;
        };
        let (row, back) = match place.checked_sub(across) {
            Some(upper) => (0, upper),
            None if is_double => (DIGIT_HEIGHT.saturating_add(1), place),
            None => (0, place),
        };
        let column = across.saturating_sub(back).saturating_sub(1);
        let left = column.saturating_mul(DIGIT_STEP).saturating_add(border);
        let top = row.saturating_add(border);
        for (y, bits) in (top..).zip(rows) {
            for (x, bit) in (left..).zip(DIGIT_BITS) {
                if bits & bit != 0 {
                    image.set_texel(x, y, RED);
                }
            }
        }
    }
    image
}
