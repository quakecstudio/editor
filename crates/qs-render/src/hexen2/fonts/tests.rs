// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::integer_division,
    reason = "test code: a failed unwrap or index is a failed test; the cells are counted whole"
)]

use super::{CONCHARS_SIZE, Glyphs, SMALL_SIZE};
use crate::mesh::Palette;

fn palette() -> Palette {
    let bytes: Vec<u8> = (0..=255_u8).flat_map(|i| [i, 1, 0]).collect();
    Palette::read(&bytes).unwrap()
}

// spec H2-23.1: Hexen II's Draw_Character masks to 511 and cuts row num >> 5, column num & 31
// of a grid 32 across and 16 down; Quake's masks to 255 and cuts a grid of 16 by 16; neither
// draws the space once masked
#[test]
fn a_character_is_cut_from_its_fonts_grid() {
    let hexen2 = Glyphs::Hexen2.cell(33 + 256).unwrap();
    assert_eq!(
        hexen2,
        [[1.0 / 32.0, 9.0 / 16.0], [2.0 / 32.0, 10.0 / 16.0]]
    );
    assert_eq!(Glyphs::Hexen2.cell(33 + 512), Glyphs::Hexen2.cell(33));
    assert_eq!(Glyphs::Hexen2.cell(32), None);
    assert_eq!(Glyphs::Hexen2.cell(32 + 512), None);
    assert!(Glyphs::Hexen2.cell(32 + 256).is_some());
    let quake = Glyphs::Quake.cell(0x41).unwrap();
    assert_eq!(quake, [[1.0 / 16.0, 4.0 / 16.0], [2.0 / 16.0, 5.0 / 16.0]]);
    assert_eq!(Glyphs::Quake.cell(0x41 + 256), Some(quake));
    assert_eq!(Glyphs::Quake.cell(32 + 256), None);
    assert_eq!(Glyphs::high(b'A'), 0x41 + 256);
    assert_eq!(Glyphs::high(255), 511);
}

// spec H2-23.1: Draw_SmallCharacter draws a character below the space as none, a small letter
// as its capital, one past '_' as none and the rest less 32, from a grid 16 across and 4 down;
// it draws nothing for 0
#[test]
fn a_small_character_is_mapped_into_its_font() {
    let cell = |n: u16| {
        let (row, column) = (f32::from(n / 16), f32::from(n % 16));
        [
            [column / 16.0, row / 4.0],
            [(column + 1.0) / 16.0, (row + 1.0) / 4.0],
        ]
    };
    assert_eq!(Glyphs::small(b'A'), Some(cell(33)));
    assert_eq!(Glyphs::small(b'a'), Some(cell(33)));
    assert_eq!(Glyphs::small(b'z'), Some(cell(58)));
    assert_eq!(Glyphs::small(b'0'), Some(cell(16)));
    assert_eq!(Glyphs::small(b'_'), Some(cell(63)));
    assert_eq!(Glyphs::small(b'+'), Some(cell(11)));
    for none in [0, 31, b' ', b'`', b'{', 200] {
        assert_eq!(Glyphs::small(none), None, "{none}");
    }
}

// spec H2-23.1: Draw_Init makes each font's 0 the transparent 255 and loads them at 256 by 128
// and 128 by 32; a font of fewer bytes is none
#[test]
fn a_fonts_zero_is_transparent() {
    let palette = palette();
    let mut bytes = vec![7_u8; SMALL_SIZE[0] * SMALL_SIZE[1]];
    bytes[1] = 0;
    let image = palette.font_image(&bytes, SMALL_SIZE).unwrap();
    assert_eq!((image.width, image.height), (128, 32));
    assert_eq!(image.rgba[3], 255);
    assert_eq!(image.rgba[4..8], [0, 0, 0, 0]);
    assert!(palette.font_image(&bytes[1..], SMALL_SIZE).is_none());
    let big = vec![1_u8; CONCHARS_SIZE[0] * CONCHARS_SIZE[1]];
    let image = palette.font_image(&big, CONCHARS_SIZE).unwrap();
    assert_eq!((image.width, image.height), (256, 128));
}
