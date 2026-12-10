// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use super::ClassColors;

/// `gfx/player.lmp`'s rows: the first, then 14 for each of classes 2, 3 and the rest.
const LMP_ROWS: usize = 1 + 3 * 14;
/// The first byte of class 2's rows after the first, whose `color_offsets` entry is 0.
const CRUSADER: usize = 256;

/// A `gfx/player.lmp` of all 255, with `marks` set: (byte, value).
fn lmp(marks: &[(usize, u8)]) -> ClassColors {
    let mut bytes = vec![255; LMP_ROWS * 256];
    for &(at, value) in marks {
        bytes[at] = value;
    }
    ClassColors::new(bytes)
}

// spec H2-22.9: R_TranslatePlayerSkin's table moves each index its class's shirt row marks
// (not 255) to the chosen colour's row, 1 to 10, then each its trousers row marks, which wins;
// a colour of 0 or over 10 moves none
#[test]
fn a_class_translates_its_marked_indices() {
    // Crusader: index 5 is marked in both rows, index 6 in the shirt's only.
    let colors = lmp(&[
        (CRUSADER + 5, 0),
        (CRUSADER + 6, 0),
        (CRUSADER + 256 + 5, 0),
        // Colour 4's row, the shirt's choice, and colour 2's, the trousers'.
        (CRUSADER + 512 + 3 * 256 + 5, 40),
        (CRUSADER + 512 + 3 * 256 + 6, 41),
        (CRUSADER + 512 + 256 + 5, 20),
    ]);
    let table = colors.table(2, 0x42).unwrap();
    assert_eq!((table[5], table[6], table[7]), (20, 41, 7));
    // No trousers: the shirt keeps index 5.
    assert_eq!(colors.table(2, 0x40).unwrap()[5], 40);
    let identity: Vec<u8> = (0..=255).collect();
    for none in [0x00, 0xb0, 0xbb, 0xff] {
        assert_eq!(
            colors.table(2, none).unwrap().to_vec(),
            identity,
            "{none:#x}"
        );
    }
    // Paladin's rows start 28 rows on.
    let paladin = lmp(&[
        (CRUSADER + 28 * 256 + 9, 0),
        (CRUSADER + 28 * 256 + 512 + 9, 33),
    ]);
    assert_eq!(paladin.table(1, 0x10).unwrap()[9], 33);
    assert_eq!(paladin.table(2, 0x10).unwrap()[9], 9);
}

// spec H2-22.9: a class outside color_offsets, or a row past the file's end, which C reads
// past, gives no table; colours that read no row need none
#[test]
fn a_class_or_row_out_of_range_gives_no_table() {
    let colors = lmp(&[]);
    assert!(colors.table(0, 0x11).is_none());
    assert!(colors.table(6, 0x11).is_none());
    assert!(colors.table(5, 0x11).is_some());
    let short = ClassColors::new(vec![255; 3 * 256]);
    assert!(short.table(2, 0x11).is_none());
    assert_eq!(short.table(2, 0).unwrap()[200], 200);
    assert!(ClassColors::new(Vec::new()).table(2, 0).is_some());
}

// spec H2-23.6: FindColor gives each of the shirt and trousers its chosen colour's entry at
// the last index the class's row marks, the mark itself for colour 0 or one over 10, what
// the caller held when no index is marked, and 0 and 0 for class 0
#[test]
fn find_color_reads_the_last_marked_index() {
    let colors = lmp(&[
        // Crusader's shirt row marks 5 and 9; the trousers row marks 7.
        (CRUSADER + 5, 50),
        (CRUSADER + 9, 90),
        (CRUSADER + 256 + 7, 70),
        // Colour 3's row (the shirt's) at 9, colour 1's (the trousers') at 7.
        (CRUSADER + 512 + 2 * 256 + 9, 133),
        (CRUSADER + 512 + 7, 111),
    ]);
    assert_eq!(colors.find_color(2, 0x31, [1, 2]), [133, 111]);
    // Colour 0 and colour 11 take the marks themselves.
    assert_eq!(colors.find_color(2, 0x0b, [1, 2]), [90, 70]);
    assert_eq!(colors.find_color(0, 0x31, [1, 2]), [0, 0]);
    // The Necromancer's rows mark nothing: the caller's are kept.
    assert_eq!(colors.find_color(3, 0x31, [1, 2]), [1, 2]);
    // Past color_offsets, or past the file, C reads past its arrays: the caller's are kept.
    assert_eq!(colors.find_color(6, 0x31, [1, 2]), [1, 2]);
    let short = ClassColors::new(vec![7; 2 * 256]);
    assert_eq!(short.find_color(2, 0x31, [1, 2]), [1, 2]);
}
