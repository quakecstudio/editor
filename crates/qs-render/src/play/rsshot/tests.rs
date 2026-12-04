// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use super::{ReadPixels, Stamps, mip_color, shrink, write_pcx};
use crate::mesh::tests::palette;
use crate::picture::read_pcx;
use crate::play::{Pics, Play};

/// The test palette as `SCR_RSShot_f` reads `host_basepal`: colour `i` is `(i, 2i, 3i)`.
fn colours() -> [[u8; 3]; 256] {
    core::array::from_fn(|i| {
        let i = u8::try_from(i).unwrap();
        [i, i.wrapping_mul(2), i.wrapping_mul(3)]
    })
}

// spec QW-18.5: the PCX's header, its rows from the top of an image whose rows run from the
// bottom, a byte with both high bits set after 0xc1, then 0x0c and the palette
#[test]
fn the_pcx_is_written_from_the_top() {
    let palette = colours();
    // The bottom row 0xc0, 1; the top row 2, 0xff.
    let pcx = write_pcx(&[0xc0, 1, 2, 0xff], [2, 2], &palette);
    assert_eq!(pcx[..4], [0x0a, 5, 1, 8]);
    assert_eq!(pcx[4..16], [0, 0, 0, 0, 1, 0, 1, 0, 2, 0, 2, 0]);
    assert!(pcx[16..64].iter().all(|&b| b == 0));
    assert_eq!(pcx[64..70], [0, 1, 2, 0, 2, 0]);
    assert!(pcx[70..128].iter().all(|&b| b == 0));
    assert_eq!(pcx[128..134], [2, 0xc1, 0xff, 0xc1, 0xc0, 1]);
    assert_eq!(pcx[134], 0x0c);
    assert_eq!(pcx[135..], *palette.as_flattened());
    // Read back as any PCX is.
    let image = read_pcx(&pcx).unwrap();
    assert_eq!((image.width, image.height), (2, 2));
    assert_eq!(image.rgba[..4], [2, 4, 6, 255]);
}

// spec QW-18.4: `MipColor` takes the first colour nearest by the sum of the squared
// differences
#[test]
fn mip_color_takes_the_first_nearest() {
    let palette = colours();
    assert_eq!(mip_color(&palette, [5, 10, 15]), 5);
    assert_eq!(
        mip_color(&palette, [6, 11, 16]),
        5,
        "(6,12,18) is 3 away, (5,10,15) 3"
    );
    assert_eq!(
        mip_color(&[[9; 3]; 256], [0, 0, 0]),
        0,
        "the first of equals"
    );
    let mut far = [[0; 3]; 256];
    far[200] = [255, 255, 255];
    assert_eq!(mip_color(&far, [255, 255, 255]), 200);
}

// spec QW-18.4: each pixel is the integer average of the frame's under it, stored red, blue,
// green, in place in the one buffer
#[test]
fn the_frame_is_averaged_in_place() {
    // Four by two pixels, rows from the bottom, shrunk to two by one.
    let mut buf: Vec<u8> = [
        [10, 20, 30],
        [12, 22, 32],
        [1, 2, 3],
        [3, 4, 5],
        [14, 24, 34],
        [16, 26, 36],
        [5, 6, 7],
        [7, 8, 9],
    ]
    .concat();
    shrink(&mut buf, [4, 2], [2, 1]);
    assert_eq!(buf[..6], [13, 33, 23, 4, 6, 5]);
    // A side wider than the frame takes at least one pixel, read after the last write: the
    // first pixel's own colour, then that pixel again, whose write falls past the buffer.
    let mut one = vec![10, 20, 30];
    shrink(&mut one, [1, 1], [2, 1]);
    assert_eq!(one, [10, 30, 20]);
}

// spec QW-18.4: the screenshot is 320 by 200 of a layer at least that big, the colour of each
// pixel matched as red, blue, green, with the date, the server and the name right-aligned at
// the top, rows 10 apart, each character's 0 drawn as 255; spec QW-18.5: as a PCX
#[test]
fn the_screenshot_is_stamped_at_the_top_right() {
    let mut pics = Pics::new();
    pics.draw_chars = vec![0; 128 * 128];
    let mut play = Play::new(palette(), pics, b"");
    play.screen = [640, 480];
    // Red 5, green 15, blue 10, which is stored 5, 10, 15: colour 5.
    let rgba = [5, 15, 10, 255].repeat(640 * 400);
    let frame = ReadPixels {
        width: 640,
        height: 400,
        rgba: &rgba,
    };
    let stamps = Stamps {
        date: b"Thu Dec  4 13:08:00 2026",
        server: b"local",
        name: b"player\0hidden",
    };
    let image = read_pcx(&play.remote_screenshot(frame, stamps)).unwrap();
    assert_eq!((image.width, image.height), (320, 200));
    let at = |x: usize, y: usize| image.rgba[(y * 320 + x) * 4..][..3].to_vec();
    let frame_colour = vec![5, 10, 15];
    let stamp = vec![255, 254, 253];
    assert_eq!(at(0, 199), frame_colour);
    // The date, 24 characters from x 128, rows 0 to 7.
    assert_eq!(at(127, 0), frame_colour);
    assert_eq!(at(128, 0), stamp);
    assert_eq!(at(319, 7), stamp);
    assert_eq!(at(128, 8), frame_colour);
    // The server, 5 characters from x 280, rows 10 to 17.
    assert_eq!(at(279, 10), frame_colour);
    assert_eq!(at(280, 10), stamp);
    assert_eq!(at(280, 17), stamp);
    assert_eq!(at(280, 9), frame_colour);
    // The name up to its 0, 6 characters from x 272, rows 20 to 27.
    assert_eq!(at(271, 20), frame_colour);
    assert_eq!(at(272, 27), stamp);
    assert_eq!(at(272, 28), frame_colour);
    // A layer narrower than 320 keeps the frame's own width.
    play.screen = [300, 480];
    let small = [5, 15, 10, 255].repeat(100 * 400);
    let frame = ReadPixels {
        width: 100,
        height: 400,
        rgba: &small,
    };
    let image = read_pcx(&play.remote_screenshot(frame, stamps)).unwrap();
    assert_eq!((image.width, image.height), (100, 200));
}
