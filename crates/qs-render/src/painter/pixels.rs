// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! The images that a program makes itself, as 8 bits of each colour (FTEMAT-10.4).

use qc_vm::convert::{double_to_float, float_to_uint};
use qs_sim::client_program::{Image as MadeImage, ImageFormat};

use crate::mesh::Image;
use crate::{CHANNEL_MAX, RGB, RGBA_BYTES};

/// A share of a colour, from 0 to 1, as a byte.
fn byte_of(share: f32) -> u8 {
    const HALF: f32 = 0.5;
    let value = float_to_uint(share.clamp(0.0, 1.0) * f32::from(CHANNEL_MAX) + HALF);
    u8::try_from(value).unwrap_or(CHANNEL_MAX)
}

/// The field of `bits` bits of `pixel` that starts at bit `from`, as a byte.
fn field(pixel: u32, from: u32, bits: u32) -> u8 {
    let most = 1_u32.wrapping_shl(bits).wrapping_sub(1);
    let value = pixel.wrapping_shr(from) & most;
    byte_of(double_to_float(f64::from(value) / f64::from(most)))
}

/// A 16-bit float.
fn half_float(bytes: [u8; 2]) -> f32 {
    const EXPONENT: u32 = 10;
    const EXPONENT_BITS: u16 = 0x1f;
    const FRACTION_BITS: u16 = 0x3ff;
    const FRACTIONS: f32 = 1024.0;
    const BIAS: i32 = 15;
    const LEAST: i32 = -14;
    const SIGN: u16 = 0x8000;
    let bits = u16::from_le_bytes(bytes);
    let fraction = f32::from(bits & FRACTION_BITS) / FRACTIONS;
    let exponent = bits.wrapping_shr(EXPONENT) & EXPONENT_BITS;
    let size = match exponent {
        0 => fraction * 2.0_f32.powi(LEAST),
        EXPONENT_BITS if bits & FRACTION_BITS == 0 => f32::INFINITY,
        EXPONENT_BITS => 0.0,
        _ => (1.0 + fraction) * 2.0_f32.powi(i32::from(exponent).saturating_sub(BIAS)),
    };
    if bits & SIGN == 0 { size } else { -size }
}

/// The pixels of `bytes`, each of `N` bytes.
fn each<const N: usize>(
    bytes: &[u8],
    color: impl Fn([u8; N]) -> [u8; RGBA_BYTES],
) -> Vec<[u8; RGBA_BYTES]> {
    let pixels = bytes.as_chunks::<N>().0;
    pixels.iter().map(|pixel| color(*pixel)).collect()
}

/// The pixels of `bytes`, each of a byte, in the colours of `palette`.
fn indexed<const N: usize>(
    bytes: &[u8],
    count: usize,
    color: impl Fn([u8; N]) -> [u8; RGBA_BYTES],
) -> Vec<[u8; RGBA_BYTES]> {
    let (pixels, palette) = bytes.split_at_checked(count).unwrap_or((bytes, &[]));
    let palette = each(palette, color);
    let of_index = |index: &u8| palette.get(usize::from(*index)).copied();
    let colors = pixels
        .iter()
        .map(|index| of_index(index).unwrap_or_default());
    colors.collect()
}

impl From<&MadeImage> for Image {
    fn from(made: &MadeImage) -> Self {
        const GREEN_565: (u32, u32) = (5, 6);
        const RED_565: (u32, u32) = (11, 5);
        const BLUE_565: (u32, u32) = (0, 5);
        const SHIFTS_4444: [u32; RGBA_BYTES] = [12, 8, 4, 0];
        const BITS_4444: u32 = 4;
        const SHIFTS_10: [u32; RGB] = [0, 10, 20];
        const BITS_10: u32 = 10;
        const ALPHA_2: (u32, u32) = (30, 2);
        let [width, height] =
            [made.width, made.height].map(|side| u32::try_from(side).unwrap_or(0));
        let count = usize::try_from(width.saturating_mul(height)).unwrap_or(0);
        let bytes = &*made.pixels;
        let grey = |share: f32| {
            let shade = byte_of(share);
            [shade, shade, shade, CHANNEL_MAX]
        };
        let depth = |bytes: [u8; RGBA_BYTES], most: u32| {
            let value = f64::from(u32::from_le_bytes(bytes)) / f64::from(most);
            grey(double_to_float(value))
        };
        let mut rgba = match made.format {
            ImageFormat::Rgba8 => each(bytes, |pixel| pixel),
            ImageFormat::Rgba16Float => each(bytes, |[a, b, c, d, e, f, g, h]| {
                [[a, b], [c, d], [e, f], [g, h]].map(|part| byte_of(half_float(part)))
            }),
            ImageFormat::Rgba32Float => {
                let floats = each(bytes, |part| {
                    [byte_of(f32::from_le_bytes(part)); RGBA_BYTES]
                });
                let pixels = floats.as_chunks::<RGBA_BYTES>().0;
                let pixels = pixels
                    .iter()
                    .map(|pixel| pixel.map(|[channel, ..]| channel));
                pixels.collect()
            }
            ImageFormat::Rgb32Float => {
                let floats = each(bytes, |part| {
                    [byte_of(f32::from_le_bytes(part)); RGBA_BYTES]
                });
                let pixels = floats.as_chunks::<RGB>().0.iter();
                let colors = pixels.map(|[[r, ..], [g, ..], [b, ..]]| [*r, *g, *b, CHANNEL_MAX]);
                colors.collect()
            }
            ImageFormat::Depth16 => each(bytes, |[a, b]| depth([a, b, 0, 0], u32::from(u16::MAX))),
            ImageFormat::Depth24 => {
                const MOST: u32 = 0x00ff_ffff;
                each(bytes, |[a, b, c]| depth([a, b, c, 0], MOST))
            }
            ImageFormat::Depth32 => each(bytes, |pixel| grey(f32::from_le_bytes(pixel))),
            ImageFormat::R8 => each(bytes, |[r]| [r, 0, 0, CHANNEL_MAX]),
            ImageFormat::R16Float => each(bytes, |pixel| {
                [byte_of(half_float(pixel)), 0, 0, CHANNEL_MAX]
            }),
            ImageFormat::R32Float => each(bytes, |pixel| {
                [byte_of(f32::from_le_bytes(pixel)), 0, 0, CHANNEL_MAX]
            }),
            ImageFormat::Rg8 => each(bytes, |[r, g]| [r, g, 0, CHANNEL_MAX]),
            ImageFormat::Rgb565 => each(bytes, |pixel| {
                let pixel = u32::from(u16::from_le_bytes(pixel));
                let [r, g, b] =
                    [RED_565, GREEN_565, BLUE_565].map(|(from, bits)| field(pixel, from, bits));
                [r, g, b, CHANNEL_MAX]
            }),
            ImageFormat::Rgba4444 => each(bytes, |pixel| {
                let pixel = u32::from(u16::from_le_bytes(pixel));
                SHIFTS_4444.map(|from| field(pixel, from, BITS_4444))
            }),
            ImageFormat::A2Bgr10 => each(bytes, |pixel| {
                let pixel = u32::from_le_bytes(pixel);
                let [r, g, b] = SHIFTS_10.map(|from| field(pixel, from, BITS_10));
                let (from, bits) = ALPHA_2;
                [r, g, b, field(pixel, from, bits)]
            }),
            ImageFormat::Palette24 => indexed(bytes, count, |[r, g, b]| [r, g, b, CHANNEL_MAX]),
            ImageFormat::Palette32 => indexed(bytes, count, |color| color),
        };
        rgba.resize(count, [0; RGBA_BYTES]);
        Self {
            width,
            height,
            rgba: rgba.into_flattened(),
        }
    }
}
