// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::indexing_slicing,
    reason = "test code: a bad index is a failed test"
)]

use super::image;

// spec H2-25.14: the cross is uHexen2's pixmap, white, its solid texels' alpha 224, drawn 16
// by 16: QuakeWorld's cross shifted half its texel, each arm 2 pixels wide
#[test]
fn the_cross_is_the_pixmap_at_half_size() {
    let cross = image();
    assert_eq!((cross.width, cross.height), (16, 16));
    let alpha = |x: usize, y: usize| cross.rgba[(y * 16 + x) * 4 + 3];
    assert_eq!(cross.rgba[0..3], [255, 255, 255]);
    let solid: Vec<(usize, usize)> = (0..16)
        .flat_map(|y| (0..16).map(move |x| (x, y)))
        .filter(|&(x, y)| alpha(x, y) != 0)
        .collect();
    assert!(solid.iter().all(|&(x, y)| alpha(x, y) == 224));
    // The vertical arm's dots at rows 1-2, 5-6, 9-10, 13-14, columns 7-8; the horizontal row
    // 7-8, columns 1-2, 5-6, 9-10, 13-14.
    let mut expected: Vec<(usize, usize)> = Vec::new();
    for y in [1, 2, 5, 6, 9, 10, 13, 14] {
        expected.extend([(7, y), (8, y)]);
    }
    for x in [1, 2, 5, 6, 9, 10, 13, 14] {
        expected.extend([(x, 7), (x, 8)]);
    }
    expected.sort_by_key(|&(x, y)| (y, x));
    expected.dedup();
    assert_eq!(solid, expected);
}
