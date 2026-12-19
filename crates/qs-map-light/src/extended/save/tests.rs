// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    reason = "test code: a failed unwrap or index is a failed test, and the numbers are small"
)]

use super::*;
use crate::Vec3;
use crate::extended::output::Styled;

/// E5BGR9's parts: the exponent and the red, green and blue channels.
fn parts(packed: u32) -> (u32, [u32; 3]) {
    let channel = |at: u32| (packed >> at) & 0x1ff;
    (
        packed >> E5_EXPONENT,
        [channel(0), channel(E5_GREEN), channel(E5_BLUE)],
    )
}

// spec LIGHT-18.11: E5BGR9 keeps three nine-bit channels under one exponent, 1 as 256 at
// exponent 16; nothing, a negative and a NaN are 0, and a channel past what it holds is held.
#[test]
fn hdr_colours_pack_to_a_shared_exponent() {
    assert_eq!(
        parts(e5bgr9(Vec3::new(1.0, 1.0, 1.0))),
        (16, [256, 256, 256])
    );
    assert_eq!(parts(e5bgr9(Vec3::new(1.0, 0.5, 0.0))), (16, [256, 128, 0]));
    assert_eq!(e5bgr9(Vec3::ZERO), 0);
    assert_eq!(e5bgr9(Vec3::new(-4.0, f32::NAN, 0.0)), 0);
    assert_eq!(parts(e5bgr9(Vec3::new(1.0e9, 0.0, 0.0))), (31, [511, 0, 0]));
    // Just under a power of two rounds up into the next exponent.
    assert_eq!(parts(e5bgr9(Vec3::new(1.999, 0.0, 0.0))), (17, [256, 0, 0]));
    assert_eq!(
        e5bgr9(Vec3::new(1.0e-10, 0.0, 0.0)),
        0,
        "too small for the least exponent"
    );
}

// spec LIGHT-18.8: an LMSHIFT byte is a signed char that shifts int's 1 as x86 does, by its
// low five bits.
#[test]
fn a_shift_byte_is_a_power_of_two() {
    assert_eq!(Scales::nth_bit(4), 16.0);
    assert_eq!(Scales::nth_bit(0), 1.0);
    assert_eq!(Scales::nth_bit(33), 2.0);
    assert_eq!(Scales::nth_bit(0xff), -(2.0_f32.powi(31)));
}

// spec LIGHT-18.12: the second .lit gives an entry's scale as the least shift of 1 that
// reaches it, at most 31.
#[test]
fn a_second_lit_gives_the_least_shift_reaching_the_scale() {
    let shift = |scale: f32| Entry::unwritten(scale).shift();
    assert_eq!(shift(16.0), 4);
    assert_eq!(shift(17.0), 5);
    assert_eq!(shift(1.0), 0);
    assert_eq!(shift(0.5), 0);
    assert_eq!(shift(-8.0), 0);
    assert_eq!(shift(1.0e20), MAX_SHIFT);
}

// spec LIGHT-18.8: GetFileSpace hands out places from four-byte boundaries, and stops past
// int's range.
#[test]
fn file_space_is_aligned_and_bounded() {
    let mut next = 0;
    assert_eq!(file_space(&mut next, 5).unwrap(), 0);
    assert_eq!(file_space(&mut next, 0).unwrap(), 8);
    assert_eq!(file_space(&mut next, 4).unwrap(), 8);
    assert_eq!(next, 12);
    let mut past = usize::try_from(i32::MAX).unwrap() + 1;
    assert_eq!(file_space(&mut past, 4), Err(LightError::Overrun));
}

// spec LIGHT-18.8: a luxel written at another size reads the face's luxel at the same
// fraction of its size, cut down.
#[test]
fn a_luxel_at_another_size_reads_the_nearest_below() {
    assert_eq!(Buffers::nearest(0, 2, 4), 0);
    assert_eq!(Buffers::nearest(1, 2, 4), 2);
    assert_eq!(Buffers::nearest(2, 3, 5), 3);
    assert_eq!(Buffers::nearest(4, 5, 3), 2);
}

/// A face of one style whose luxels, `size` across and down, are 0, 1, 2 and on.
fn counting(size: [usize; 2]) -> Finished {
    let [width, height] = size;
    Finished {
        styles: vec![Styled {
            style: 0,
            luxels: (0..width * height).map(|n| Vec3::splat(n as f32)).collect(),
            directions: (0..width * height)
                .map(|n| Vec3::new(n as f32, 0.0, 0.0))
                .collect(),
            vanilla: vec![Vec3::new(300.0, 20.0, 10.0); 4],
        }],
        width,
        height,
        vanilla: [2, 2],
        luxel: 8.0,
        lux_axes: [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ],
        world_to_lightmap: Some([[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0]]),
        coloured: false,
        warnings: Vec::new(),
    }
}

// spec LIGHT-18.8: a lightmap written at a size reads, for each luxel, the face's luxel at the
// same fraction of its size as float works it out, so even at its own size a luxel can read
// the one before it.
#[test]
fn a_lightmap_is_written_through_the_float_fraction() {
    let face = counting([29, 1]);
    let mut buffers = Buffers {
        grey: vec![0; 29],
        rgb: None,
        hdr: None,
        lux: None,
    };
    buffers.write(0, &face, [29, 1]);
    assert_eq!(buffers.grey[14], 14);
    assert_eq!(buffers.grey[15], 14, "(15 / 29.0f) * 29 is under 15");
    assert_eq!(buffers.grey[16], 16);
    let face = counting([4, 4]);
    let mut buffers = Buffers {
        grey: vec![0; 4],
        rgb: Some(vec![0; 12]),
        hdr: Some(vec![0; 16]),
        lux: Some(vec![0; 12]),
    };
    buffers.write(0, &face, [2, 2]);
    assert_eq!(buffers.grey, [0, 2, 8, 10]);
    assert_eq!(buffers.rgb.unwrap()[9..12], [10, 10, 10]);
    let hdr = buffers.hdr.unwrap();
    assert_eq!(
        u32::from_le_bytes(hdr[12..16].try_into().unwrap()),
        e5bgr9(Vec3::splat(10.0 / HDR_ONE))
    );
    // The directions are written through the same fraction: luxel 0's is none, straight out
    // of the face, the others along s.
    assert_eq!(
        buffers.lux.unwrap(),
        [128, 128, 255, 255, 128, 128, 255, 128, 128, 255, 128, 128]
    );
    // A write past the buffers' end is cut off.
    let mut short = Buffers {
        grey: vec![0; 3],
        rgb: None,
        hdr: None,
        lux: None,
    };
    short.write(0, &face, [2, 2]);
    assert_eq!(short.grey, [0, 2, 8]);
}

// spec LIGHT-18.14: a direction is written along the face's axes, made a unit, each
// component (c + 1) * 128 cut to an int and held to 255; none is straight out of the face.
#[test]
fn a_direction_is_written_along_the_face_axes() {
    let axes = [
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, -1.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
    ];
    assert_eq!(Buffers::lux_bytes(Vec3::ZERO, axes), [128, 128, 255]);
    assert_eq!(
        Buffers::lux_bytes(Vec3::new(0.0, 0.0, 5.0), axes),
        [128, 128, 255]
    );
    assert_eq!(
        Buffers::lux_bytes(Vec3::new(3.0, 0.0, 0.0), axes),
        [255, 128, 128]
    );
    assert_eq!(
        Buffers::lux_bytes(Vec3::new(-3.0, 0.0, 0.0), axes),
        [0, 128, 128]
    );
    assert_eq!(
        Buffers::lux_bytes(Vec3::new(0.0, 2.0, 0.0), axes),
        [128, 0, 128]
    );
    // 1 / sqrt 2 is 0.7071..., (1.7071...) * 128 is 218.5..., cut to 218.
    assert_eq!(
        Buffers::lux_bytes(Vec3::new(1.0, 0.0, 1.0), axes),
        [218, 128, 218]
    );
    // A direction along none of the axes is none: an axis of nothing.
    let flat = [Vec3::ZERO, Vec3::ZERO, Vec3::ZERO];
    assert_eq!(
        Buffers::lux_bytes(Vec3::new(1.0, 1.0, 1.0), flat),
        [128, 128, 255]
    );
    // A NaN is cut to 0, as x86 cuts it to INT_MIN and keeps its low byte.
    assert_eq!(
        Buffers::lux_bytes(Vec3::new(f32::NAN, 0.0, 0.0), axes)[0],
        0
    );
}

// spec LIGHT-18.18: the lightmap at 16 texels a luxel of a face over the world is its colours
// as read from that lightmap, held to 255 by the brightest channel and cut to bytes; its HDR
// before the hold; its grey bytes and its directions 0.
#[test]
fn a_decoupled_faces_vanilla_lightmap_has_colours_only() {
    let face = counting([4, 4]);
    let mut buffers = Buffers {
        grey: vec![9; 5],
        rgb: Some(vec![0; 15]),
        hdr: Some(vec![0; 20]),
        lux: Some(vec![9; 15]),
    };
    buffers.write_vanilla(1, &face);
    assert_eq!(buffers.grey, [9, 0, 0, 0, 0]);
    assert_eq!(buffers.rgb.unwrap()[3..6], [255, 17, 8]);
    assert_eq!(buffers.lux.unwrap()[..6], [9, 9, 9, 0, 0, 0]);
    let hdr = buffers.hdr.unwrap();
    assert_eq!(
        u32::from_le_bytes(hdr[4..8].try_into().unwrap()),
        e5bgr9(Vec3::new(300.0 / HDR_ONE, 20.0 / HDR_ONE, 10.0 / HDR_ONE))
    );
}

// spec LIGHT-18.18: a face's DECOUPLED_LM record is its width and height in two bytes each,
// its place in four, then its matrix row by row as eight floats, little-endian; an unlit
// face's is no size, place -1 and a matrix of 0.
#[test]
fn a_decoupled_record_is_forty_bytes() {
    let record = Decoupled {
        extent: [3, 0x102],
        offset: 0x0403_0201,
        world_to_lightmap: [[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0]],
    }
    .bytes();
    assert_eq!(record.len(), DECOUPLED_BYTES);
    assert_eq!(record[..8], [3, 0, 2, 1, 1, 2, 3, 4]);
    assert_eq!(record[8..12], 1.0_f32.to_le_bytes());
    assert_eq!(record[36..40], 8.0_f32.to_le_bytes());
    let unwritten = Decoupled::UNWRITTEN.bytes();
    assert_eq!(unwritten[4..8], (-1_i32).to_le_bytes());
    assert!(
        unwritten
            .iter()
            .enumerate()
            .all(|(i, &b)| (4..8).contains(&i) || b == 0)
    );
}
